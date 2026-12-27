# Bot 资料契约（Bot Profile Contract）

> 2026-12-18 锁定。主 Bot 与未来用户克隆的子 Bot 共用同一份资料模型：`crates/sousou-bot/src/profile.rs`。
>
> **2026-12-27 更新**：品牌 = 菜单（`menus.brand_name`），`latin` / `backup_bot` 已删除；模板里 `{英文}` / `{备用}` 仅作兼容（分别展开为品牌名 / 空串）。资料按每个 BOT 自己的菜单品牌解析（`brand_for_bot`）。
> 目的：一方面让编排工作台可点击手机顶部头像/标题查看并配置「Telegram 资料页」，另一方面为推广列表中用户自建机器人建立统一资料要求（强制名称/签名、对齐校验、收益发放与改资料后能力禁用）。

## 1. Telegram 侧能力边界（哪些能通过 Bot API 设置）

| 资料页元素 | Bot API | 说明 |
| --- | --- | --- |
| 机器人名称（显示名） | ✅ `setMyName`（0–64 字符） | 资料页标题与聊天标题；支持品牌变量模板。 |
| 简介（签名 / 资料页 bio） | ✅ `setMyShortDescription`（0–120 字符） | 资料页「简介」区域。 |
| 描述（聊天开场说明） | ✅ `setMyDescription`（0–512 字符） | 首次打开与 Bot 的私聊、未发送 `/start` 前显示。 |
| 命令列表 | ✅ `setMyCommands`（分 scope） | 唯一来源 `commands.rs`，启动时发布。 |
| 输入框左侧菜单按钮 | ✅ `setChatMenuButton` | 文案来自品牌配置 `brand_menu_button`（默认 `{英文}发现`），见 `brand.rs`。 |
| 头像 | ❌ 仅 @BotFather | Bot API 不可修改。 |
| @username | ❌ 仅 @BotFather | 创建后不可经 Bot API 修改，只能换号。 |
| 资料页「打开应用」/ 主 Mini App | ❌ 仅 @BotFather | 主 Mini App 配置决定。 |
| 资料页「消息 / 静音 / 更多」、二维码 | ❌ 客户端原生 UI | 不属于 Bot 配置。 |
| 顶部广告位 | ❌ Telegram Ads | Sponsored Message 由 Telegram Ads 投放，Bot 不可配置。 |
| 认证徽章 | ❌ Telegram 官方 | 不可申请式设置。 |

## 2. 数据模型与存储

`BotProfile { name, short_description, description }` 保存**模板**（支持 `{品牌}` `{频道}` 及英文别名 `{brand}` `{channel}`；`{英文}`/`{latin}` 兼容展开为品牌名、`{备用}`/`{backup}` 展开为空串），设置 key：

- `bot_profile_name`（默认 `{品牌}`, 上限 64 字符）
- `bot_profile_short_description`（默认 `🔍 发送关键词，寻找群组、频道与视频 · {品牌}`, 上限 120 字符）
- `bot_profile_description`（默认品牌版全网搜索说明, 上限 512 字符）

`BotProfile::resolved(&Brand) -> ResolvedBotProfile` 负责品牌展开、空值回退默认模板与按字符数裁剪；所有入口只消费 `ResolvedBotProfile`，禁止在各处自行拼接资料文案。

## 3. 推送与后台入口

- `profile::push_to_token(token, &ResolvedBotProfile)` 是唯一推送实现：依次 `setMyName` / `setMyShortDescription` / `setMyDescription`。
  - Bot 启动：`handlers::configure_bot_profile` 在发布命令后调用同一推送。
  - 后台保存：`POST /api/admin/bot-profile` 写库后对每个已配置 Token 的端点 best-effort 推送，返回 `synced` 数量与逐端点 `errors`（无 Token 时只保存本地）。
- API：
  - `GET /api/admin/bot-profile` → `{ profile, resolved, defaults, limits, username, menu_button }`
  - `POST /api/admin/bot-profile` `{ name?, short_description?, description? }`（空串恢复默认模板）→ `{ ok, profile, resolved, synced, errors }`
- 编排工作台 UI：点击模拟手机顶部头像/标题 → 手机内渲染 Telegram 风格 Bot 资料页（实时预览），右侧面板为资料编辑区（名称 / 简介 / 描述 + 字符计数 + 恢复默认文案 + 保存并应用），并展示只读边界（头像、@username、打开应用、菜单按钮）。资料字段不入 `menu_items`，与菜单树解耦。

## 4. 克隆 Bot 的资料约束（后续推广列表 / 收益判定复用）

- 用户克隆 BOT 运行同一份后端能力；名称可自定义但必须包含当前菜单品牌名（`brand.name`，大小写不敏感），简介与描述由平台**强制沿用全局模板**：
  1. 名称校验：`profile::validate_sub_bot_name`；默认名 `default_sub_bot_name`（`{品牌}助手`）。不符合关键词约束直接拒绝；
  2. 期望资料：`profile::named_profile(&global_profile, &brand, &bot_name)`（名称取实例名，简介/描述取全局 `BotProfile` 模板）；
  3. 系统级 BOT 由后台手动添加 Token（受益人为品牌名），用户克隆 BOT 只在系统级 BOT 根菜单最后一行「克隆机器人」对话中接收 Token（发送者 uid 即受益人与 owner）；绑定通过 `sub_bot::bind_bot_instance` 推送 `profile::push_to_token`；
  4. 用户克隆 BOT 启动与每次工作前调用 `sub_bot::guard_user_bot_profile`（30s 缓存），用 `getMyName / getMyShortDescription / getMyDescription` 回读并与期望 `diff`：
     - 对齐 → `profile_aligned=true, revenue_enabled=true`；
     - 漂移（改名/改签名/改描述，或品牌变更后名称失去品牌词）→ 立即停用 `is_active=false`、`profile_aligned=false, revenue_enabled=false`，并由该子 BOT 通知受益人；本次更新不处理。
- 不得为克隆 Bot 另建资料结构或另一套推送逻辑；期望值、实测值与差异判定必须复用 `profile.rs`，详见 `docs/sub-bot-contract.md`。
- 资料模板变更（品牌配置变化）后，所有依赖它的主 Bot / 克隆 Bot 会在下次推送或校验时按同一 `ResolvedBotProfile` 对齐。

## 5. 验证

- `profile.rs` 单测覆盖：默认资料按品牌展开、超长裁剪到 Telegram 上限、`diff` 检测名称/简介漂移。
- 编排页 CDP 检查：顶部点击打开资料页、右侧编辑、保存保存本机（无 Token 时 `synced=0` 且提示仅本地）、返回聊天。
