# Bot API 能力缺口台账（fork 待补 + 我们自己的接入面）

> 状态：**现行台账（2026-12-29 建）**。**不是标准、不是承诺**，只记录「Bot API 有、我们（fork 或本项目）还没有」的每一项，供以后批量补齐。
> 上游依据：`telegram-bot-ui` 技能仓库 `skills/telegram-bot-ui/references/ui-changelog.md`（`bot_api: "10.5"`，verified 2026-11-22）+ `bot-api-coverage.md`。
> 我们当前 SDK：**自维护 fork `78725449/Rust-TGBot-API`**，`Cargo.toml` 固定 rev `4ef364bd23d2b699d0de697070bdbdf14c036e9c`
> = 上游 master + PR #1470（`bot-api-10-0`）。**它的 CHANGELOG 最高只到 `TBA 10.0`**。
> 关联：`docs/tech-debt.md` TD-024（fork 的来由与「上游合了再切回 crates.io」）。

## 怎么读这张表

- **状态**列：`fork 有`（SDK 已暴露，我们还没用）/ `fork 无`（SDK 里没有，要补 payload/type）/ `我方未用`（SDK 有、本项目没用）。
- 「补法」：`schema.ron + codegen`（fork 内正规做法：`crates/teloxide-core/schema.ron` 是手写 schema，
  `cargo run --features codegen -- ` 生成 `payloads/` 与 `types/`）；`手写文件`（在 `crates/teloxide-core/src/types|payloads/`
  加一个文件 + 在 `types.rs` / `payloads.rs` 的 `// END BLOCK` 内登记）；`JsonRequest 兜底`（teloxide 公开的
  `Payload` + `JsonRequest` 扩展点，**已有先例**：我们上次的 `setMySettings` 就是这么发的，见 `bot_launch.rs`）。
- 优先级：`P0` = 重做界面声明模型时会立刻用到；`P1` = 有价值但不阻塞；`P2` = 观察。

## 一、Bot API 9.4–9.6（fork 已覆盖的部分）

| 能力 | 版本 | fork 状态 | 我方 | 备注 |
|---|---|---|---|---|
| 按钮 `style`（`primary`/`success`/`danger`） | 9.4 | fork 有（`InlineKeyboardButton.style: Option<String>`、`KeyboardButton.style`） | **未用** | 我们 `ButtonSpec` 没有 `style` 字段；bot-ui 的「每屏最多一个 primary / danger 只给确认过的破坏动作」直接靠它 |
| 按钮 `icon_custom_emoji_id` | 9.4 | fork 有 | **未用** | 同上：`ButtonSpec` 无该字段 |
| `date_time` MessageEntity | 9.5 | fork 有（`MessageEntityKind::DateTime`） | **未用** | 客户端本地化时间，比服务器拼日期串好 |
| `savePreparedKeyboardButton` / `request_managed_bot` | 9.6 | fork 有 | 未用 | 与 managed_bot 相关；暂不需要 |
| 私聊 topics（`createForumTopic`） | 9.3 | fork 有 | 未用 | 可选：把订单/告警分主题 |
| `sendMessageDraft`（纯文本草稿） | 9.5 起全员可用 | fork 有（`send_message_draft.rs`，只有 text/entities） | **未用** | 流式回答的「感知延迟」手段；10.3 才加的 `can_stop` 没有 |
| `deleteMessageReaction` / `deleteAllMessageReactions` | 10.0 | fork 有 | 未用 | — |
| `answerGuestQuery` / `guest_message` update | 10.0 | fork 有 | 未用 | 客态查询；暂不需要 |
| `send_live_photo` / `get_managed_bot_token` / `replace_managed_bot_token` | 10.0 | fork 有 | 已在用（managed_bot） | — |

## 二、fork 没有、需要补的能力（按优先级）

| # | 能力 | 版本 | 该版本新增的 API | 补法 | 优先级 |
|---|---|---|---|---|---|
| C-01 | **Rich Messages**（Rich HTML） | 10.1 | `sendRichMessage`、`sendRichMessageDraft`、`InputRichMessage`、`RichBlock*`/`RichText*`（含 `<tg-button-row>`、compact table、可折叠 quote）、`editMessageText` 的 `rich_message` | schema.ron + codegen（类型面大，需单独立项） | **P0** |
| C-02 | **Ephemeral messages**（群内只对一个人可见） | 10.2–10.4 | `sendMessage` 的 `receiver_user_id` / `callback_query_id`、`editEphemeralMessageText/Media/Caption/ReplyMarkup`、`deleteEphemeralMessage`、`ReplyParameters.ephemeral_message_id`、`BotCommand.is_ephemeral`、`Message.receiver_user` | schema.ron + codegen | **P1** |
| C-03 | **HTML Widgets** | 10.4 | `sendWidget`、`sendSharedWidget`、`widget_query` / `shared_widget_query` / `answerWidgetQuery`、`editMessageWidgetData`、`editSharedWidgetData` | 手写（结构复杂）+ `widget_query` 的 update 路由要进 `allowed_updates` | P2 |
| C-04 | **Disabled inline buttons** | 10.3 | `InlineKeyboardButton.disabled: {}` | 手写（一个字段） | **P0（小、便宜，做声明模型时就要用）** |
| C-05 | **`inline_keyboard` 上的 `force_reply`** | 10.3 | `InlineKeyboardMarkup.force_reply: bool` | 手写（一个字段） | **P1** |
| C-06 | **草稿的 Stop** | 10.3 | `sendMessageDraft` 的 `can_stop` / `keep_on_stop`、`stopped_message_generation` update | 手写（3 个字段 + 1 个 update filter） | P1 |
| C-07 | **Rich 按钮 `RichMessageButton`** | 10.3 | rich 文档内嵌按钮（`<tg-button action>`） | 随 C-01 | P1 |
| C-08 | **10.5 `setMySettings` 正式化** | 10.5 | `setMySettings`（inline 模式、topics、callback_query_mode、…）、`getMe` → `BotFullInfo`（`active_usernames`、`inline_query_placeholder`、`needs_inline_query_location`、`has_topic_sidebar`） | 手写；**我们目前是 `JsonRequest` 兜底**，上游有类型后删自定义 | P2 |
| C-09 | join-request query | 10.1 | `answerChatJoinRequestQuery`、`sendChatJoinRequestWebApp` | 手写 | P2 |
| C-10 | custom emoji entity 的完整校验面 | 6.2 起 | `getCustomEmojiStickers` 有；`custom_emoji_id` 已支持 | 不用补 | — |

**单点确认（我 grep 过 fork 全量，确认没有）**：`widget_query` / `sendWidget` / `RichMessage` / `rich_message` /
`Ephemeral` / `is_ephemeral` / `receiver_user` / `disabled`（inline button 字段）/ `can_stop` /
`stopped_message_generation` / `force_reply`（inline keyboard 字段）/ `setMySettings` / `BotFullInfo`。

## 三、我们（本项目）该补的「接入面」

这些不是 API 缺口，是「SDK 有 / API 有，但我们这边没有落点」。**做界面声明模型重做时会一起做**。

| # | 缺什么 | 现在 | 影响 | 落点 |
|---|---|---|---|---|
| M-01 | `ButtonSpec` 没有 `style` | 只有 `text` / `kind` / `target` + 一堆 `source_*` | 无法表达 primary / danger（「一个主按钮」「危险动作要确认」全靠文案） | `sousou-core/src/view.rs::ButtonSpec` + `render_frame` 出 `InlineKeyboardButton.style` |
| M-02 | `ButtonSpec` 没有 `icon_custom_emoji_id` | 同上 | 无法用 custom emoji 图标 | 同上 |
| M-03 | `ButtonSpec` 没有 `disabled` | 同上 | 「已提交」按钮无法置灰（只能删掉） | 同上 + 等 C-04 进 fork |
| M-04 | 一个集中的「界面投递」出口 | `send_message(` 散在 **11 个文件、44 处** | 加一个新面（rich/ephemeral/widget）要改 11 个地方 | 收成一个 `TelegramSurface`（或 `MessageSink`），把「发什么面」和「为什么发」分开 |
| M-05 | `callback_data` 的 64 字节护栏 | 没有统一校验（`mi:` 令牌绕过了长度问题，但普通动作回调没护栏） | 中文 1 字 3 字节，长参数会被 Telegram 退 | 一个 `pack_callback`（bot-ui 的 `flows.py::pack` 做法：超限直接报错，不让服务端拒） |
| M-06 | 「stale press」语义 | 有 `mi:` 令牌一次性语义（token 消费） | 旧消息上的按钮需要「被 ack 且什么都不改」 | 在 interaction token 上补版本号（bot-ui `flows.py` 第 2 点：每次渲染 bump version） |
| M-07 | Back stack | 没有（`Back` 是普通动作） | 多步流程没有「返回上一步并带状态」 | 会话模型（见 `docs/` 里关于界面的设计） |
| M-08 | 语言（i18n） | 文案硬编码中文 | 全是中文，无法本地化；`setMyCommands` 也没有 `language_code` | `render` 层 + `commands.rs` 的 `set_my_commands`（现在只传 scope，没传 language） |
| M-09 | 观测量：界面事件 | `traffic_events` 有了 | 「用户点没点、点了什么面」不完整 | 与声明模型一起设计 |

## 四、怎么验证（以后补的时候用）

1. **fork 侧**：补完一个 payload 后 `cargo check -p sousou-bot` 能调到该类型；`cargo test -p sousou-bot` 全过；
   fork 自身 `cargo test -p teloxide-core` 过（它自带 schema 校验）。
2. **我方侧**：`cargo nextest run --offline --workspace` → 580 passed（2026-12-29 实测）；
   `core_contract` 34 条守卫；JS 语法门禁（CI `frontend` job 全量 `node --check`）。
3. **行为侧**：`server_contract` / `admin_console` 的既有断言不能改（`callback_data` 值、命令表 26 条、菜单快照 138 页/387 按钮）。

## 五、和「重做声明模型」的关系（一句话）

**这份台账里的 API 缺口，不影响声明模型重做**；重做先做「模型 + 仿真器」（跟 Bot API 版本无关），
新面（Rich / Widget / Ephemeral）按需接：`fork 有就直接用`，`fork 没有就 `JsonRequest` 兜底先跑通，
等上游合并再换正式类型。
