# 命令注册表契约（Stage 9 当前口径）

> 状态：**已实施（2026-12-27）**；**2026-12-29 起方向被 `command-subject-contract.md` 取代**（「命令指向 Page/Action」「kind = menu/flow/utility」「`/start` 是命令」三处要改）。实施完成前本文仍描述现状。配套：`result-region-contract.md` §8、`docs/archive/stage9-result-region-plan-2026-12-26.md`。

> 实现：`sousou-bot/src/commands.rs`（唯一命令声明与投影）；旧 `CapabilityManifest` / `CapabilityModule` 命令声明已删除。

## 1. 唯一入口

- 命令只声明：`command / title / scope / kind / admin_only / published / order / aliases / target`。
- `scope` 只认 `bot / channel / group`；`kind` 只认 `menu / flow / utility`。
- `menu` 命令只能指向 `Page`；`flow / utility` 命令指向 `Action`；**Channel + Action 被 `EntrypointSpec::validate` 拒绝**（`channel_action_unsupported`）。
- 别名只参与路由，不进入左栏、不发布到 Telegram 命令菜单；同一作用域内主命令与别名全局唯一。
- `published` 只控制 Telegram 命令菜单投影（`set_my_commands`：私聊 / 群成员 / 群管理员），**不阻断手动命令路由**；频道命令不推送 Telegram 命令菜单。
- 运行时按明确 `CommandScope` 查找，不做跨作用域兜底：
  - 私聊 → `bot`
  - 群组 → 先 `group + admin_only`，再 `group`（不回落私聊）
  - 频道 → 仅 `channel`（`handle_channel_post` 处理频道命令）
- 未识别命令、越权群管命令直接拒绝；`/start` 深链/归因/入群验证前置钩子保留为网关例外。

## 2. 当前冻结入口（26 条）

| 作用域 | 命令 | kind | target |
|---|---|---|---|
| bot | `/start /help /hotkeys /rank /key /invite /recharge /privacy` | menu | `cmd:bot:<command>` 页面 |
| bot | `/submit /report` | flow | `submit.create` / `report.create` |
| bot | `/cancel` | utility | `system.cancel_input` |
| group | `/config`（admin_only） | menu | `cmd:group:config` 页面 |
| group | `/warn /unwarn /mute /unmute /ban /unban /kick /del`（admin_only） | utility | `group.moderation.*` |
| group | `/warns /verify /mygroup /cancel` | utility | `group.moderation.warns` / `group.member.verify` / `group.member.mygroup` / `system.cancel_input` |
| group | `/search`（别名 `/s`、`/so`） | utility | `search.query` |
| channel | `/config` | menu | `cmd:channel:config` 页面 |

群管治理动作通过 `GroupModerationPort` 执行，不直接依赖 `TgBot` / `Message`；回复目标与命令参数由中性 `ActionEnv` 字段进入动作。频道 `/config` 页面令牌绑定频道 `chat_id`，点击用户即实际执行者。

## 3. 参数与落地

- 页面型命令：查表 → `MenuDoc` 页面 → `runtime` 渲染（群/频道调用传入真实 `chat_id`，交互令牌绑定聊天）。
- 动作型命令：参数写入 `ActionInput["command_args"]`，由动作自己的 handler/input handler 解析；不在 `message.rs` 写业务参数分支。
- 群内普通消息与 `/s /so /search` 共用同一套搜索门禁（命令判定由注册表反查 `search.query`，不再硬编码前缀）。
- 后台左列只读取 `catalog.entrypoints(kind=menu)`；命令本身不能在编排器里创建/删除；Flow/Utility 不进左树。
