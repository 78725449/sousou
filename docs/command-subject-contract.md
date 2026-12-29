# 命令是主体：命令 / 流程 / 话术契约（2026-12-29 定稿方向）

> 状态：**契约（设计定稿，尚未实施）**。2026-12-29 与用户逐条确认的方向，替代
> `docs/command-registry-contract.md` 的 §1–§2 里「命令指向页面 / 命令指向动作」那一段
> （旧文在实施完成前仍描述现状；冲突以本文为准）。
> 关联：`docs/code-quality-standard.md` §3.6（能力插件三契约）、`docs/bot-api-capability-gaps.md`
> （Bot API 面与缺口）、`docs/menu-brand-contract.md`（菜单 = 品牌）。

## 0. 一句话

**命令是主体。** 一条命令 = 一个功能 = 一条**交互流水线（flow）**。
菜单编排只作用于**话术层**与**导航**（改说法、加导航按钮、编排主页），不定义流程。

## 1. 五个概念（边界，定死）

```
① 面 Surface      —— Telegram 机制给定的入口位置，不可自定义
     斜杠命令（手打） / 输入框命令菜单（setMyCommands 投影） / /start 首条推送
     / 聊天窗口左下角菜单按钮（setChatMenuButton） / 深链 t.me/<bot>?start=<payload>
     面只回答「在哪出现、怎么被点到」。

② 命令 Command    —— 一个功能一个：name / aliases / scope / admin_only /
                     published / order / description / flow
     命令只声明「我是谁、谁能用、我的流程是哪条」。

③ 流程 Flow       —— 命令的 body。**代码声明**，步骤序列，不可被编排改骨架。
     只有 5 种步骤：Ask / Choose / Show / Call / Done。

④ 话术 Copy       —— 默认文案由**代码**给（开发者写），**编排只写覆盖**（DB）。
     字段 key 固定（见 §3），一个不多一个不少。

⑤ 会话 Session    —— 流程运行态：第几步、已填什么、过期时间、归属谁。
     可序列化、有 TTL、可取消；**必须走运行时**，不许动作自存。
```

**`/start` 不是命令**：它是「面」的落点（`start_push` 的首条推送 = 主页）。
主页是**唯一可自由编排的页面树**（因为它没有业务流程，只有内容）。

## 2. 命令面与按钮（最实质的一条改动）

- **按钮指向命令**，不指向页面：`ButtonBinding::Command { command }`。
  点按钮 = 触发那条命令的流程，由**该命令自己**决定接下来干嘛。
- 取消 `ButtonBinding::Page`（页面不是独立概念；页面只是「某条命令某一步的渲染」）。
- 编排可以**新建导航按钮**（指向别的命令 / URL / 变量），但**不能**在某个命令的流程里塞步骤。
- 主页（`MenuDoc`）是页面树，树上按钮可以绑 `Command` / `Url` / `Variable`。

```
编排者可做                    不可做
───────────────────────────   ───────────────────────────
改命令/步骤的文案（覆盖）        改步骤数、步骤顺序
加导航按钮（指向命令/URL）        改某步要什么参数、怎么校验
编排主页那棵树                  改命令的 effect（读/写/支付/外部）
调 published / order / 描述     改 scope / admin_only 的判定
```

## 3. 话术字段表（`CommandCopy`，编排器只认这些 key）

| 字段 key | 默认由谁写 | 编排可改 | 用途 |
|---|---|---|---|
| `command.description` | 开发者 | ✅ | `setMyCommands` 的那一行描述 |
| `command.entry_hint` | 开发者 | ✅ | 命令入口处 1–2 行提示 |
| `step.<id>.title` | 开发者 | ✅ | 该步标题 |
| `step.<id>.prompt` | 开发者 | ✅ | 该步正文 / 问题 |
| `step.<id>.placeholder` | 开发者 | ✅ | 输入框占位（可选） |
| `step.<id>.hint` | 开发者 | ✅ | 附加说明（可选） |
| `button.<id>.label` | 开发者（默认） | ✅ | 按钮文字；**编排新建的导航按钮 label 归编排** |
| （不可改）步骤清单 / 跳转 / 校验 / effect | 开发者 | ❌ | 流程骨架 |

```rust
/// 命令自带的话术默认值（开发者在命令声明里写）。
/// 默认值永远在代码里；编排只存「与默认不同」的覆盖项。
pub struct CommandCopy {
    pub description: String,                   // command.description
    pub entry_hint: String,                    // command.entry_hint
    pub steps: BTreeMap<StepId, StepCopy>,     // step.<id>.*
    pub buttons: BTreeMap<ButtonId, String>,   // button.<id>.label
}

pub struct StepCopy {
    pub title: String,
    pub prompt: String,
    pub placeholder: String,
    pub hint: String,
}
```

**规则**：
- 覆盖只存差异 → 「撤销覆盖」= 删除那一行，默认值自动生效（不需要备份默认）。
- 覆盖键必须是 `(command, step id or button id)`，且 `step id` 必须属于该命令的
  `FlowDef.steps`；不认的 key 拒绝存（守卫 3）。
- 命令进系统**不改任何编排**，`/xxx` 就能跑出正确结果（因为默认文案齐全）——这是验收判据之一。

## 4. 存储分工（定死）

| 东西 | 存哪 | 编排可改 | 说明 |
|---|---|---|---|
| 命令清单（名字/别名/scope/权限/描述/flow） | **代码**（命令注册表） | ❌（改代码） | 唯一来源；`published` 决定进不进 `setMyCommands` |
| 流程步骤（step 清单/跳转/校验） | **代码**（`FlowDef`） | ❌ | 命令的 body |
| 步骤默认文案 | **代码**（`CommandCopy`） | — | 兜底 |
| 文案覆盖 | **DB**（`menu_revisions` 的覆盖段） | ✅ | key = `(command, step)` / `(command, button)` |
| 按钮（含指向命令） | **DB**（编排） | ✅ 增删 | `binding: Command(name) / Url / Variable` |
| 主页页面树 | **DB**（`MenuDoc`） | ✅ | 唯一可自由编排的页 |
| 会话 | DB / KV（`PendingActionSession`） | — | 运行态 |

**编排页左树读代码注册表（命令清单），右面板写 DB 覆盖。**
「主页显示的命令」「菜单编排页的命令」都必须是**注册到系统的命令**（可查、可校验）。

## 5. 三层约束力（对开发这条命令的约束）

**编译期**
1. `CommandSpec.flow: FlowId` 必须在流程注册表里（写错 → 启动失败）。
2. `ActionEnv` / `CapabilityContext` 里**没有** `Message` / `CallbackQuery` / `chat_id` / `message_id`
   （想碰 Telegram 就写不出来；需平台能力就开一个中性端口）。
3. 动作必须声明 `ActionEffect`（Read/Write/Payment/External）；`preview` 模式下
   Payment/External **运行时拒绝**。
4. `ActionOutcome` 是中性结果（`Show / Ask / Choose / Call / Done` + `Data / Refresh`），
   **不能**返回「我要发什么消息」这种形状。

**守卫（`core_contract`）**
5. 每条命令必须有一个 `flow`（或——仅主页——指向 `Menu`）；不得悬空。
6. 每条 `flow` 至少 1 条 scenario 测试（事件序列 → 效果序列）。
7. 覆盖键必须 = 该 flow 已声明的 step id / button id（多一个 key 即 fail）。
8. `scope` / `admin_only` 只在一处声明（不得在别处再写一份）。
9. 同一 `ActionId` 不得被两条命令各写一份实现（唯一实现）。
10. 按钮的 `Command(name)` 必须能在注册表里查到（悬空 fail）。

**运行时**
11. 会话只走 `Session`（TTL / 取消 / 跨重启可续）；不许动作自己存状态。
12. `callback_data` 只能由运行时令牌生成（64 字节上限由它保证）。
13. 发布前用该 flow 的 `steps` 校验覆盖键。

## 6. 开发一条命令的流程（定成 7 步）

```
1. 写命令声明 + 默认文案（对着 §3 的字段表写）
   CommandSpec { command, aliases, scope, admin_only, published, order, flow }
   CommandCopy { description, entry_hint, steps{...}, buttons{...} }
   ★ 写完即「可被编排」——不用等编排者动手

2. 写流程骨架 FlowDef
   steps: [Ask(target) → Call(validate) → Call(create) → Done]
   每步一个纯函数：输入 (session, 上一步结果) → 下一步 + 结果

3. 接依赖（窄端口）
   只能用 CapabilityContext 的窄端口（storage / search / payment / …）；
   缺端口 → 加端口，不许直接拿 SearchEngine / Telegram 对象

4. 写 scenario 测试
   事件序列 → 断言效果序列 + 状态迁移；不启动 bot、不连 Telegram

5. 进系统
   编排页立刻能看到这条命令（含默认文案）+ 它的步骤清单（只读）

6. 编排（可选）
   覆盖文案 / 加导航按钮 / 调 published & order

7. 发布（revision）
   发布前按 flow 的 steps 校验覆盖键
```

**DoD（做完的判据）**：`cargo nextest --offline --workspace` 过；该 flow 至少 1 条 scenario
（含一个失败分支）；`core_contract` 不新增白名单；**不改任何编排时 `/xxx` 就能跑对**。

## 7. 现有 26 条命令怎么归位（迁移表，粗排）

| 现在 | 现在 kind | 新模型 |
|---|---|---|
| `/start` | Menu → page | **面**（`start_push` 的落点 = 主页），**移出命令表** |
| `/help` `/privacy` | Menu → page | 命令 + 单步 `Show` 流程（静态内容） |
| `/hotkeys` `/rank` `/invite` `/recharge` `/key` | Menu → page | 命令 + 流程（`Show` 一屏 + `Choose` 分支；`/key` 的「热门 / 7 天到期」= Choose） |
| `/submit` `/report` `/cancel` | Flow/Utility → action | 命令 + 流程（已有多步逻辑，迁到 step 声明） |
| 群管 13 条（`/warn…` `/verify` `/mygroup` `/search`） | Utility → action | 命令 + 流程（单步 Call + Done） |
| 群 / 频道 `/config` | Menu → page | 命令 + 流程（Show 一屏 + 按钮 → 命令/动作） |
| 广告下单 / 充值 / 提现（按钮进） | 不是命令，是 action | 命令 + 流程（`published: false`，只由按钮触发） |

**现状量化（2026-12-29 量 `crates/sousou-core/tests/fixtures/stage5/manual-menu-v5.json`）**：
138 个页面；从 `cmd:bot:key` 可达 **95 页**（69%）、`cmd:bot:recharge` 82、`cmd:bot:help` 66、
`cmd:bot:start` 58；136 页连成一个连通分量（另两个各自孤立）；**58 页被 ≥2 条命令共用**；
387 个按钮里 128 个（**33%**）是「返回/刷新」样板；31 页只有 0–1 个按钮；
`/key` → `page:migrated:0106` → 变量模板这条链就是「流程藏在页面数据里」的实证。
新模型下命令表 ≈ 25–30 条（每条都有 flow），主页是唯一可自由编排的页。

## 8. 分期切片（不一次全推）

| # | 切片 | 内容 | 验收 |
|---|---|---|---|
| 1 | 契约 | 本文档（设计定稿，不改代码） | 用户确认方向 |
| 2 | 样板（流程文案可覆盖） | 选 **广告下单**（已有 7 步状态机；`ad_step_question` 是纯函数）→ 声明成 `Flow`；只加「每步文案可覆盖」 | 改文案前后流程行为完全一致 |
| 3 | 挂到命令 | `commands.rs` 的 `EntryTarget` 加 `Flow`；挑 `/report`（最简单）迁过去 | 该命令走 flow，且编排页能看到默认文案 |
| 4 | 约束 | 守卫（§5 的 5–10）+ `ButtonBinding::Command` + 覆盖键校验 | 守卫全过、无新增白名单 |
| 5 | 按域铺开 | 逐域迁移；最后把 `/start` 移出命令表、`MenuDoc` 只剩主页 | 138 页收敛 |

## 9. 不做的事（边界）

- 不在编排页改流程骨架（步骤数/顺序/校验/effect）。
- 不保留 `ButtonBinding::Page`（不恢复「命令指向页面」的旧模型）。
- 不把 `/start` 当命令（它是面）。
- 不新增「页面」这个独立概念（页面 = 命令某一步的渲染）。
- 不为「兼容旧编排数据」留第二套运行分支（一次性迁移）。
