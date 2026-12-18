# BOT 与克隆机器人契约（父子 Bot Contract）

> 2026-12-18 锁定，2026-12-19 按「系统级多 BOT / 用户克隆 BOT」重新收敛。
> 实现：`migrations/0038_sub_bot_instances.sql`、`0039_bot_clone_menu.sql`、`crates/sousou-bot/src/sub_bot.rs`、`profile.rs`、`token_crypto.rs`、`handlers.rs`、`crates/sousou-admin/src/console.rs`。

## 1. 两类 BOT 与口径

| 类型 | 创建入口 | 受益人 | 说明 |
| --- | --- | --- | --- |
| 系统级多 BOT | 后台 **BOT管理 → BOT列表 → 添加BOT**（手动输入 Token）；环境变量 `TELOXIDE_TOKEN` / `BOT_MATRIX_CONFIG` 的主 BOT 也归入此类 | **品牌名**（`brand.name`），不是用户 | 由系统托管，不经过 Bot 会话传递 Token；不归属任何用户 |
| 用户克隆 BOT | 系统级 BOT 对话：**我的 → 克隆机器人** | **发送 Token 的 Telegram 用户**（`owner_tg_uid`） | 该用户即来源/受益人，享有渠道收益分成 |

- **渠道 = Bot**（`bot_username`），**受益人 = 渠道收益归属**。`BOT列表` 统一用「受益人」列，避免和用户列表的「来源」混淆。
- **用户列表**「频道/群组/bot」列显示 `x/x/x`：该用户作为来源/受益人的频道数 / 群组数 / 创建的克隆 BOT 数；仅有克隆 BOT、尚未有频道群组的用户也会出现在用户列表。
- `search_tasks.bot_username` 与 `submission_reviews.source_bot_username` 已按真实渠道记录；`search_logs` 仍写 profile mode，日志渠道归因见 TD-015。

## 2. 共用与独立（唯一实现）

**共用**：同一棵 `menu_items`、同一 `PageView`/`pages.rs`、同一 `MultiBotOrchestrator::launch_bot_runtime`、同一 `SearchEngine`、命令/能力/钱包/收录审核；不复制菜单或业务表。

**独立**：`bot_username` / `bot_id`、`owner_tg_uid`、加密 Token、自定义 `bot_name`、`is_active`、`profile_aligned / profile_drift / revenue_enabled`。

- 主 Bot 仍来自环境变量；DB 实例由 supervisor 每 20 秒对账：启用则拉起、停用/删除则停止、`token_cipher` 变更则重启。
- 删除实例只停止平台托管并删除平台记录，不删除 Telegram 上的 Bot。

## 3. 系统级多 BOT（后台添加）

- `BOT列表` 页列出：环境变量托管的系统 BOT（只读）+ 后台添加的系统 BOT（DB `owner_tg_uid IS NULL`）+ 用户克隆 BOT（DB `owner_tg_uid IS NOT NULL`）。
- 「添加BOT」仅创建/更新**系统级** BOT：输入 Token + 名称（必须包含品牌关键词，默认 `{品牌}助手`），`owner_tg_uid` 强制为空，受益人显示品牌名。
- 后台不能把已被用户克隆的 BOT 再作为系统 BOT 添加；也不能把系统 BOT 当作用户克隆添加。
- 系统 BOT 启动时由 `profile::push_to_token` 下发平台名称/简介/描述；可后台改名、同步资料、启停、删除（环境变量托管行只读）。

## 4. 用户克隆 BOT（系统 BOT 对话创建）

- 系统级 BOT 的「我的」菜单有「🤖 克隆机器人」（`me_clone_bot` 内置页 / `bot.clone` 能力）；用户克隆 BOT 的菜单渲染层会隐藏该入口，不能继续克隆。
- 流程：
  1. 用户点击开始 → 进入 `PendingInput::CloneBotToken`（仅私聊）；提示用户到 @BotFather 获取 Token；
  2. 用户发送 Token 或整段 BotFather 消息 → 平台提取 Token（`sub_bot::extract_bot_token`），**立即删除含 Token 的消息**；
  3. `getMe` 校验 Token → username/bot_id；Token 用 `BOT_TOKEN_ENC_KEY` 认证加密；
  4. 发送者 `uid` 直接写入 `owner_tg_uid`（受益人）；
  5. 名称初始化为平台默认名（必须含品牌关键词），推送 `BotProfile` 的简介/描述；
  6. 通过该子 Bot 尝试向用户私聊推送使用规则（`sub_bot::usage_rules`）；若用户尚未 /start 子 Bot，则在系统 BOT 回执中附上规则全文。
- 每个用户最多 `MAX_SUB_BOTS_PER_USER = 3` 个；同一 Bot 不能重复绑定给其他用户。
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
