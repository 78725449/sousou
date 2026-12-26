# 阶段 1 · 动作注册表 + 钱包纵线落地（2026-12-26）

> 状态：**阶段 1 完成**。动作运行时、features 骨架、钱包原子动作、通用待续输入会话和目录接口已落地；`me.recharge` / 重复 `wallet.withdraw` 的旧执行分支已删除。

## 1. 已完成

### 1.1 动作运行时

- `crates/sousou-bot/src/actions/mod.rs`
  - `ActionRegistry`：启动时由 `features::register_all` 注册，重复 id/非法定义立即报错。
  - 新增数据结果 `ActionOutcome::Data` 与链接结果 `ActionOutcome::Url`，覆盖原子动作输出契约。
  - 未知动作返回明确提示，不再静默 `Ack`。
- `crates/sousou-bot/src/actions/session.rs`
  - 通用 `PendingActionSessions` / `StoredActionSession` / `PendingActionSession`。
  - 只保存 `action_id / step / partial_inputs / prompt_message_id / expires_at`，不定义流程 DSL。
- `BotRuntimeContext` 新增 `action_sessions`，所有 6 处运行/测试上下文构造同步。

### 1.2 features 骨架

- `crates/sousou-bot/src/features/mod.rs`
  - `register_all` 注册各领域动作。
  - `catalog(registry)` 投影 `OrchestrationCatalog { actions, entrypoints, variables }` 并做交叉校验。
- `features/system.rs`
  - `system.cancel_input`：清除当前用户待续动作会话。
- `features/wallet/`
  - `wallet.recharge.options`（Read → Data）
  - `wallet.recharge.create_order`（Payment → Url，缺金额时自身 Prompt）
  - `wallet.withdraw.request`（Write，自身提示「金额 地址」，校验后写提现单并冻结收益）
  - `input.rs` 归属钱包域；变量声明 `充值金额` 及其模板 `recharge_amounts` 已投影。

### 1.3 运行时接入

- 新增 `handlers/action_runtime.rs`：负责 Telegram 回调/消息与 `ActionOutcome` 之间的唯一适配，不承载领域分支。
- `callbacks.rs`：`me.recharge`、`wallet.withdraw` 旧回调映射到对应新 `action_id`，最终都走 `ActionRegistry::execute`。
- `handlers/message.rs`：
  - 普通文本优先进入 `PendingActionSessions`，再由动作自己的 input handler 推进；
  - `/cancel` 优先清理通用动作会话；
  - `/recharge` 改为直接调用 `wallet.recharge.create_order`。
- 后台新增只读目录接口：`GET /api/admin/orchestration-catalog`，返回 `features::catalog` 与校验结果。

### 1.4 旧路径清理

已删除：

- `capabilities::dispatch` 的 `me.recharge` / `wallet.withdraw` 分支；
- `capabilities::me::action_recharge`、`capabilities::earn::action_withdraw`；
- `PromptSpec::RechargeCustom` / `RechargePreset` / `Withdraw`；
- 回调中的 `withdraw_prompt` / `recharge_custom_prompt` / `recharge_preset` 及旧 `InputKind::RechargeAmount` / `WithdrawRequest` 输入分支；
- 旧 `handlers/flows.rs` 的充值/提现流程与 `set/take_recharge_return_order` 返回关联存储。

> 说明：旧 `capabilities::catalog` / `menu/modules` / preview 映射中的 `me.recharge` 字符串仍为阶段 4/5 的菜单/目录旧壳，已不在执行链路上；按阶段计划继续删除。

## 2. 预览与副作用

- `wallet.recharge.create_order` 在 `preview=true` 时只返回提示，不调用 `PaymentService::create_order`。
- `wallet.withdraw.request` 在 `preview=true` 时只校验金额/地址，不调用 `create_withdrawal`，不改变钱包余额。
- 测试覆盖真实运行与预览两条路径。

## 3. 验证结果

```text
cargo test --offline -p sousou-core --quiet             116 lib + 6 integration passed
cargo test --offline -p sousou-bot --lib --quiet        101 passed
cargo test --offline -p sousou-admin --lib --quiet      5 passed
cargo check --offline --workspace --quiet               passed
```

新增测试覆盖：

- 重复 action id 注册直接 panic；
- 内置注册表包含钱包/系统动作且契约无违规；
- 运行时 catalog 可校验，包含 `充值金额` 变量和 `recharge` 入口；
- 充值先 Prompt、再输入金额创建订单；非法输入保持提示；无支付配置返回明确 Toast；
- 提现提示、非法输入、预览零副作用、真实提交冻结余额；
- `PendingActionSessions` 存取、取出和 TTL 过期清理。

## 4. 下一步

进入阶段 2：继续把其余领域动作迁入 `features/*` 并拆掉 `capabilities::dispatch` 剩余大动作分支，随后推进变量/数据投影与阶段 3 的完整纵线；阶段 4/5 再迁菜单运行时、前端与持久化，最终清零旧壳。
