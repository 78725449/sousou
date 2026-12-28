# BOT 与克隆机器人契约（父子 Bot Contract）

> 2026-12-18 锁定，2026-12-19 按「系统级多 BOT / 用户克隆 BOT」重新收敛。
> 实现：`migrations/0038_sub_bot_instances.sql`、`0039_bot_clone_menu.sql`、`crates/sousou-bot/src/sub_bot.rs`、`profile.rs`、`token_crypto.rs`、`handlers/mod.rs`、`crates/sousou-admin/src/console/`。

## 1. 两类 BOT 与口径

| 类型 | 创建入口 | 受益人 | 说明 |
| --- | --- | --- | --- |
| 系统级多 BOT | 后台 **BOT管理 → BOT列表 → 添加BOT**（手动输入 Token）；环境变量 `TELOXIDE_TOKEN` / `BOT_MATRIX_CONFIG` 的主 BOT 也归入此类 | **品牌名**（`brand.name`），不是用户 | 由系统托管，不经过 Bot 会话传递 Token；不归属任何用户 |
| 用户克隆 BOT | 系统级 BOT 根菜单最后一行：**🤖 克隆机器人**（用户克隆 BOT 点击该入口时经 `clone_bot` 深链跳主 BOT `/start` 直达克隆页） | **发送 Token 的 Telegram 用户**（`owner_tg_uid`） | 该用户即来源/受益人，享有渠道收益分成 |

- **渠道 = Bot**（`bot_username`），**受益人 = 渠道收益归属**。`BOT列表` 统一用「受益人」列，避免和用户列表的「来源」混淆。
- **用户列表**「频道/群组/bot」列显示 `x/x/x`：该用户作为来源/受益人的频道数 / 群组数 / 创建的克隆 BOT 数；仅有克隆 BOT、尚未有频道群组的用户也会出现在用户列表。
- `search_tasks.bot_username` 与 `admission_reviews.source_bot_username` 已按真实渠道记录；`search_logs` 仍写 profile mode，日志渠道归因见 TD-015。

## 2. 共用与独立（唯一实现）

**共用**：同一棵 `menu_items`、同一 `PageView` / `result_views/`、同一 `handlers/bot_launch.rs::launch_bot_runtime`、同一 `SearchEngine`、命令/能力/钱包/收录审核；不复制菜单或业务表。

**独立**：`bot_username` / `bot_id`、`owner_tg_uid`、加密 Token、自定义 `bot_name`、`is_active`、`profile_aligned / profile_drift / revenue_enabled`。

- 主 Bot 仍来自环境变量；DB 实例由 supervisor 每 20 秒对账：启用则拉起、停用/删除则停止、`token_cipher` 变更则重启。
- **平台主 BOT / 系统 BOT 目录唯一来源**：`sub_bot::platform_bot_directory(env_usernames, instances)` 汇总 env 与 DB 系统级 BOT（`owner_tg_uid IS NULL`）；`BotRuntimeContext::platform_bot_directory()` 在运行时实时读取（DB 增删系统 BOT 无需重启）。主 BOT 优先取环境变量首个主 BOT，否则取最早创建且启用的系统级 DB BOT；克隆冲突校验与克隆入口回跳目标共用该目录，不新增 BOT 角色字段。
- 删除实例只停止平台托管并删除平台记录，不删除 Telegram 上的 Bot。

## 3. 系统级多 BOT（后台添加）

- `BOT列表` 页列出：环境变量托管的系统 BOT（只读）+ 后台添加的系统 BOT（DB `owner_tg_uid IS NULL`）+ 用户克隆 BOT（DB `owner_tg_uid IS NOT NULL`）。
- 「添加BOT」仅创建/更新**系统级** BOT：输入 Token + 名称（必须包含品牌关键词，默认 `{品牌}助手`），`owner_tg_uid` 强制为空，受益人显示品牌名。
- 后台不能把已被用户克隆的 BOT 再作为系统 BOT 添加；也不能把系统 BOT 当作用户克隆添加。
- 系统 BOT 启动时由 `profile::push_to_token` 下发平台名称/简介/描述；可后台改名、同步资料、启停、删除（环境变量托管行只读）。

## 4. 用户克隆 BOT（系统 BOT 对话创建）

- 「🤖 克隆机器人」固定在根菜单最后一行（`slot=4, sort=10`；迁移 `0046` 将旧「我的 → 克隆机器人」迁至首页）。系统级 BOT 点击直接打开 `me_clone_bot` 克隆页；用户克隆 BOT 点击同一节点时，交付层 `render_frame::page_parts_tracked` 将其改写为 `https://t.me/<main_bot>?start=<clone_bot token>`（`TrafficPurpose::CloneBot`），主 BOT `/start` 验明目标后直接渲染克隆页（带返回），再由用户点击「开始克隆」。用户克隆 BOT 不能通过伪造菜单回调直接打开克隆页；若目录中不存在可回跳的系统主 BOT，则交付层直接隐藏该入口，避免出现点不开的死按钮。
- 克隆页文案与链接（2026-12-19 对齐参考版）：
  - 页面只读模板 `body_vars::me_clone_bot`（唯一文案来源），首段 `➕ 克隆{品牌}机器人：` + 4 条能力/收益/资料守卫说明；不再有「开始克隆」按钮与第二层提示页，点入口即展示说明并等待转发。
  - 动态链接变量（`sub_bot::clone_bot_page_vars`，模板中引用）：`{快捷创建}` = `https://t.me/newbot/<当前Bot>/bot`（Telegram Managed Bots 快捷创建）；`{BotFather链接}` = `https://t.me/BotFather`；`{新建机器人命令}` = `https://t.me/BotFather?start=newbot`；`{当前Bot链接}` = `https://t.me/<当前Bot>`（可见文本 `@<当前Bot>`）；`{头像命令}` = `https://t.me/BotFather?start=setuserpic`。全部以 HTML 内嵌链接渲染，后台编排编辑器中显示变量对应的可读文本。
  - 快捷创建属于 Telegram Managed Bots 能力，已全自动兜底：
  - **自动开启 Bot Management Mode**：Bot API 10.5（2026-11-22）新增 `setMySettings { can_manage_bots: true }`，系统级 BOT 在初始化（`configure_bot_profile`）和后台添加系统 BOT（`bind_bot_instance(System)` / 同步资料）时用自身 Token 自动开启，无需再进 @BotFather MiniApp 手动设置。
  - **自动接收 `managed_bot`**：系统 BOT 与克隆 BOT 走同一条 teloxide 标准轮询路径（`Dispatcher::dispatch`）。`managed_bot` 是 teloxide 的标准更新类型 `UpdateKind::ManagedBot(ManagedBotUpdated)`，由 `Update::filter_managed_bot()` 分支匹配，dispatcher 按 dptree handler description 自动把 `AllowedUpdate::ManagedBot` 加入 `allowed_updates`。依赖的 teloxide 是我们自维护的 fork `78725449/Rust-TGBot-API`（上游 master + PR #1470，`Cargo.toml` 以 git rev 固定；上游发版后改回 crates.io 版本号）。没有自写轮询器、没有原始 JSON 逃逸。
  - **自动绑定**：`handle_managed_bot_update` 用强类型 `ManagedBotUpdated{user,bot}` → `Requester::get_managed_bot_token(user_id=bot.id)` 取 Token → `bind_bot_instance(BindScope::UserClone, owner=创建者 uid)` → `send_clone_success` 发送回执/使用规则（与手动转发共用同一实现）；手动转发 BotFather Token 消息的兜底流程保持有效。
- 流程：
  1. 用户点 `🤖 克隆机器人`（系统级 BOT 直接打开克隆页；用户克隆 BOT 先经 `clone_bot` 深链回主 BOT `/start` 直达克隆页）；
  2. 用户按页面指引创建机器人，将 @BotFather 的 Token 消息**转发**给当前系统 BOT（或直接粘贴纯 Token / 复制整段 BotFather 文本）；
  3. `handle_message` 私聊自动识别 `sub_bot::looks_like_bot_token_submission`（转发消息含 Token、纯 Token、或 BotFather `Use this token / HTTP API / Keep your token` 文案）→ 进入 `clone_bot_flow`，**立即删除含 Token 的消息**；不再要求先点「开始克隆」进入 `PendingInput`；
  4. 平台提取 Token（`sub_bot::extract_bot_token`）→ `getMe` 校验 username/bot_id → `BOT_TOKEN_ENC_KEY` 认证加密；
  5. 发送者 `uid` 直接写入 `owner_tg_uid`（受益人）；
  6. 名称初始化为平台默认名（必须含品牌关键词），推送 `BotProfile` 的简介/描述；
  7. 通过该子 Bot 尝试向用户私聊推送使用规则（`sub_bot::usage_rules`）；若用户尚未 /start 子 Bot，则在系统 BOT 回执中附上规则全文。
  - 兼容：旧消息的 `a:bot.clone:start` 回调直接返回同一克隆页（不再发第二层提示）；`/cancel` 可清理遗留的 `PendingInput::CloneBotToken`。
- 每个用户最多 `MAX_SUB_BOTS_PER_USER = 3` 个；同一 Bot 不能重复绑定给其他用户。
- **BotFather 人工配置**：克隆 Bot 的所有者必须自行在 @BotFather 开启 `/setinline`（如需 Inline 查询）与 `/setinlinefeedback`（100% 或至少 10%）；平台无法代改。未开启时 Telegram 不发送 `chosen_inline_result`，该 Bot 的 Inline 选中不会被记录为 `inline_chosen`。
- 绑定、改名、后台保存全局资料均复用 `profile::push_to_token`，不另写推送逻辑。

## 5. 资料守卫（使用规则执行）

- 用户克隆 BOT 在**启动时（force）**和**每次工作入口（消息/回调/内联/群成员变更）第一步**调用 `sub_bot::guard_user_bot_profile`（30s 缓存避免每条更新都打 Telegram）。
- 期望资料 = `profile::named_profile(&global_profile, &brand, &inst.bot_name)`；实际资料 = `getMyName / getMyShortDescription / getMyDescription`；名称还必须通过 `validate_sub_bot_name`（品牌关键词）。
- 一致 → 放行，必要时恢复 `profile_aligned/revenue_enabled`。
- 漂移（改名称/签名/描述或品牌变更后失去关键词）→ 立即：
  1. `is_active=false`（supervisor 随后停止 polling）；
  2. `profile_aligned=false, profile_drift=[...], revenue_enabled=false`；
  3. **用该子 Bot 向受益人发送停用通知**；
  4. 本次更新不继续处理。
- 网络/Telegram 暂时失败不误判为违规；启动时对用户克隆 BOT 不自动覆盖资料，避免掩盖篡改。

## 6. 安全边界

- 跨 BOT 克隆深链：`clone_bot` token 由用户克隆 BOT 按真实 actor 与血缘签发，`target_ref` 记录主 BOT 用户名；`wrap_url` 对已签发的 `clone_bot` 跨 BOT 深链原样保留（不二次包装成 `/r/{token}`）；主 BOT `/start` 校验目标 BOT 与 `owner_tg_uid` 后才展示克隆页。
- Token 加密：`v1:` + hex(nonce16 || ciphertext || tag32)，HMAC-SHA256 PRF-CTR + Encrypt-then-MAC；主密钥 `BOT_TOKEN_ENC_KEY`；未配置时拒绝添加/克隆（HTTP 503 / 明确提示），主 Bot 环境变量路径不受影响。
- `token_cipher` 永不序列化/返回；后台与 MiniApp 只显示 `token_masked`。
- `/api/webapp/*` 的 `initData` 只信任平台自营 Bot Token（env `bot_endpoints`）；用户克隆 BOT 的 Token 不参与验签，避免受益人伪造任意用户身份访问钱包/订单。子 Bot 不下发 MiniApp 菜单按钮。
- MiniApp「我的 → 我的机器人」只做列表/改名/启停/解绑，**不提供 Token 绑定输入**；Token 授权唯一入口是系统 BOT 对话的「克隆机器人」。

## 7. 接口与列表

- 后台（`BOT管理 → BOT列表`）：
  - `GET /api/admin/bot-instances` → 合并 env + DB 实例，每行含 `beneficiary / kind / managed_by / can_edit`
  - `POST /api/admin/bot-instances` `{token, name?}` → 仅创建/更新系统级 BOT
  - `POST /api/admin/bot-instances/{username}/name` `{name}`
  - `POST /api/admin/bot-instances/{username}/active` `{active}`
  - `POST /api/admin/bot-instances/{username}/sync-profile`
  - `DELETE /api/admin/bot-instances/{username}`
- MiniApp（只管理当前用户自己的克隆 BOT）：
  - `GET /api/webapp/bots`
  - `POST /api/webapp/bots/{username}/name`
  - `POST /api/webapp/bots/{username}/active`
  - `DELETE /api/webapp/bots/{username}`
- 导航：`BOT管理` 分组下为 **菜单编排**（`#bots`）与 **BOT列表**（`#sub-bots`）。
- `BOT列表` 顶部容器：渠道 / 受益人 / 状态选择器 + 搜索框 + 搜索 + 添加BOT + 刷新；状态列为开关；列为 BOT / 受益人 / 状态 / 资料 / 活跃用户 / 最后活跃 / 操作。活跃用户=近7天该渠道去重搜索任务用户；最后活跃=最后处理更新或搜索任务时间；系统级与用户克隆 BOT 除受益人列外视觉与操作一致。

## 8. 对 jizhang 父子 Bot 的取舍

- 借鉴：`bot_instances` 注册表、`getMe` 校验、Token 加密、用户归属、资料初始化与状态管理。
- 不照搬：webhook + Redis Stream + 每 Bot 独立进程/队列 + 业务表按 bot_id 复制；我们所有 BOT 共用一套搜索/菜单/钱包主干，只用 supervisor 拉起独立 polling。

## 9. 后续技术债

- TD-015：子 Bot 收益结算、`total_queries` 汇总、`search_logs` 渠道字段统一。
- TD-016：如未来需在子 Bot 内打开 MiniApp，必须增加独立于 Bot Token 的平台会话签发机制。
