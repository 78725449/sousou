# 子 Bot 契约（父子 Bot / Sub-Bot Contract）

> 2026-12-18 锁定。实现入口：`migrations/0038_sub_bot_instances.sql`、`crates/sousou-core/src/models.rs::BotInstance`、`crates/sousou-bot/src/handlers.rs`（`MultiBotOrchestrator` / `launch_bot_runtime`）、`crates/sousou-bot/src/profile.rs`、`crates/sousou-bot/src/token_crypto.rs`。
> 目标：让用户自建 Bot 与平台主 Bot 共用同一套能力，而不是复制一套业务。

## 1. 口径（与运维管理一致）

| 词 | 含义 | 子 Bot 场景 |
| --- | --- | --- |
| 渠道 | Bot / 机器人（`bot_username`） | 每个子 Bot 就是一条渠道 |
| 来源 | 用户 / 受益人（`tg_user_id`） | 子 Bot 的绑定人 `bot_instances.owner_tg_uid` |

禁止把“子 Bot”叫作来源，也禁止把绑定人叫渠道。搜索任务 `search_tasks.bot_username` 与收录审核 `submission_reviews.source_bot_username` 已按真实渠道记录，子 Bot 接入后自动出现在运维筛选器中；`search_logs` 目前仍沿用 profile mode（`full_access / safe_ios`），渠道维度检索日志归因见 TD-015。

## 2. 共用与独立（唯一实现）

**共用（不复制）**：

- 同一棵 `menu_items` 菜单树与 `menu.rs` / `pages.rs` 渲染；
- 同一个 `MultiBotOrchestrator` → `launch_bot_runtime` → `dptree` handler → `PageView`；
- 同一套 `commands.rs` 命令、能力目录 `capabilities.rs`、搜索 `SearchEngine`、钱包/订单/收录审核；
- 同一个全局品牌 `brand.rs` 与全局 `BotProfile` 简介/描述模板。

**独立（仅实例身份）**：

- `bot_username`（来自 `getMe`，唯一主键）、`bot_id`、`owner_tg_uid`；
- 加密 Token `token_cipher` 与脱敏显示 `token_masked`；
- 自定义 Bot 显示名称 `bot_name`；
- 运行状态 `is_active`；
- 资料对齐状态 `profile_aligned / profile_drift / last_profile_check_at / revenue_enabled`。

## 3. 运行时模型

- 主 Bot 仍来自环境变量 `TELOXIDE_TOKEN` / `BOT_MATRIX_CONFIG`（`AppConfig.bot_endpoints`），行为不变。
- 子 Bot 存在 `bot_instances` 表，由 `MultiBotOrchestrator::spawn_sub_bot_supervisor` 每 20 秒对账一次：
  - `is_active = true` 且未运行 → 解密 Token → 拉起 `launch_bot_runtime`；
  - 被停用 / 被删除 → 发送停止信号，关闭该实例 dispatcher；
  - `token_cipher` 变化 → 停旧实例再启新实例。
- 启动器内对每个实例使用自己的渠道身份与期望资料，但共用同一个 handler/菜单/引擎。
- 删除实例只停止平台托管并删除平台记录，不会删除 Telegram 上的 Bot；Token 仍由用户在 @BotFather 管理。

## 4. 名称与资料约束

- **名称可改，但必须包含品牌关键词**：`profile::validate_sub_bot_name` 要求名称包含 `brand.name`（如「搜搜」）或 `brand.latin`（如「SouSou」），大小写不敏感，1–64 字符，无控制字符。
- 默认名：`profile::default_sub_bot_name` → `{品牌}助手`。
- 简介 / 描述：子 Bot 不可自定义，统一由 `profile::named_profile(&global_profile, &brand, &bot_name)` 生成（名称取实例 `bot_name`，简介/描述沿用全局 `BotProfile` 模板展开）。
- 平台无法通过 Bot API 强制头像 / @username / 主 Mini App（仅 @BotFather 可改）。
- 绑定、改名、后台保存全局资料时都调用 `profile::push_to_token` 推送；资料变更不会为子 Bot 另写推送逻辑。
- 资料巡检（每 10 分钟）：`profile::fetch_profile` 调 `getMyName / getMyShortDescription / getMyDescription` 与期望值比较（`ResolvedBotProfile::diff`）：
  - 对齐：`profile_aligned=true, profile_drift=[], revenue_enabled=true`；
  - 漂移：`profile_aligned=false, profile_drift=[字段...], revenue_enabled=false`，并在“对齐 → 漂移”时私聊通知绑定人；恢复对齐/后台「同步资料」后自动恢复。
- 品牌改名后已有子 Bot 若不再包含新关键词，会按漂移处理（`name`），需改名并重新同步。

## 5. Token 安全

- 落库前用 `sousou_bot::token_crypto` 加密：格式 `v1:` + hex(nonce16 || ciphertext || tag32)；构造为 HMAC-SHA256 作为 PRF 的 CTR 流加密 + Encrypt-then-MAC，随机 nonce 来自 UUID v4，校验使用常量时间比较。
- 主密钥来自环境变量 `BOT_TOKEN_ENC_KEY`（64 位 hex 或任意口令，经 SHA-256 派生）。**未配置时拒绝绑定（HTTP 503）**，主 Bot 环境变量 Token 路径不受影响。
- `BotInstance.token_cipher` 使用 `#[serde(skip_serializing)]`，任何 API 都不返回密文或明文；后台与 MiniApp 只看到 `token_masked`（如 `12345678:***`）。
- 不在日志里输出 Token 或密文。

## 6. MiniApp 身份安全边界（必须遵守）

- `/api/webapp/*` 的 `initData` **只允许用平台自营 Bot 的 Token（env `bot_endpoints`）验签**。
- 用户自建子 Bot 的 Token 由用户本人掌握；如果用它验证 `initData`，绑定人可以为任意 `user.id` 伪造签名并访问其钱包/订单/群资产，构成越权。因此 `webapp_session` 明确不加入子 Bot Token。
- 子 Bot 不下发 MiniApp 菜单按钮（`bind_webapp_menu=false`）；用户在主 Bot 的 MiniApp「我的 → 我的机器人」中绑定、改名、启停、解绑自己的子 Bot。
- 若未来要让子 Bot 内打开 MiniApp，必须引入独立于 Bot Token 的平台账号绑定/会话签发机制，不能直接信任子 Bot 签名。

## 7. 管理入口与配额

- 后台：`BOT管理 → 子 Bot`（`#sub-bots`）
  - `GET /api/admin/bot-instances`
  - `POST /api/admin/bot-instances` `{ token, name?, owner_tg_uid? }`
  - `POST /api/admin/bot-instances/{username}/name` `{ name }`
  - `POST /api/admin/bot-instances/{username}/active` `{ active }`
  - `POST /api/admin/bot-instances/{username}/sync-profile`
  - `DELETE /api/admin/bot-instances/{username}`
- MiniApp「我的 → 我的机器人」：
  - `GET /api/webapp/bots`
  - `POST /api/webapp/bots/bind` `{ token, name? }`
  - `POST /api/webapp/bots/{username}/name` `{ name }`
  - `POST /api/webapp/bots/{username}/active` `{ active }`
  - `DELETE /api/webapp/bots/{username}`
- 每个用户（来源）最多绑定 `profile::MAX_SUB_BOTS_PER_USER = 3` 个；后台管理员绑定不受归属限制，但同一 `bot_username` 全局唯一，且已属于其他用户的 Bot 不能被普通用户抢占。
- 所有后台操作写入审计日志 `bot_instance.*`。

## 8. 对 jizhang 父子 Bot 实现的取舍

**借鉴**：

- `bot_instances` 作为子 Bot 注册表，保存 owner、`getMe` 得到 username、加密 Token、状态；
- 绑定流程先 `getMe` 校验 Token，再唯一性检查、加密存储、推送资料；
- 资料漂移/能力约束以平台期望值为准，定期校验；收益能力与对齐状态绑定；
- 用户侧只能操作自己名下的实例，管理员保留全局管理。

**不照搬**：

- jizhang 是“每个租户一个 webhook 路径 + Redis Stream + 每 Bot 独立进程/队列 + 每张业务表带 bot_id 行级隔离”的 SaaS 记账模型；我们的目标是所有子 Bot 共用一套搜索/菜单/钱包主干，因此不切 webhook、不引入 Redis 队列或租户级业务表复制。
- jizhang 的套餐/到期/订阅停用是付费产品模型；当前先落实例生命周期与配额，收益归属与结算留作后续。
- jizhang 用 Fernet（Python cryptography）；我们复用 workspace 的 `sha2 + hmac + hex + uuid` 自实现认证加密，避免新增原生加密依赖。

## 9. 后续技术债（与本文同步）

- 子 Bot 的推广/收益归因：目前只记录 `owner_tg_uid`，尚未把子 Bot 带来的广告/推广收益按 owner 结算或分账。
- 子 Bot 维度的查询统计（`total_queries` 尚未从 `search_tasks` 汇总更新；`search_logs` 仍记录 profile mode 而非 `bot_username`，接入统一日志渠道字段前见 TD-015）。
- 子 Bot 后台权限分级（当前全部由管理员管理）。
- 子 Bot 内打开/使用 MiniApp 的平台级会话方案（见第 6 节安全边界）。
- 资料巡检的批量退避/告警聚合（当前简单 10 分钟巡检 + 单次通知）。
