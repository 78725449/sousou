# 命令是主体：命令 / 流程 / 话术契约（2026-12-29 定稿方向）

> 状态：**契约（设计定稿，尚未实施）**。2026-12-29 与用户逐条确认的方向，替代
> `docs/command-registry-contract.md` 的 §1–§2 里「命令指向页面 / 命令指向动作」那一段
> （旧文在实施完成前仍描述现状；冲突以本文为准）。
> 关联：`docs/menu-brand-contract.md`（菜单 = 品牌）、`docs/code-quality-standard.md` §3.6
> （能力插件三契约）、`docs/bot-api-capability-gaps.md`（Bot API 面与缺口）。

## 0. 一句话

**命令是主体。** 一条命令 = 一个功能 = 一条**交互流水线（flow）**。
菜单编排只作用于**话术层**与**导航**（改说法、加导航按钮、编排主页/启动），不定义流程。
命令**不声明入口**；入口由编排授予，斜杠是天然的底。

## 1. 五个概念（边界，定死）

```
① 面 Surface      —— Telegram 机制给定的入口位置，不可自定义
     斜杠命令（手打） / 输入框命令菜单（setMyCommands 投影） / /start 首条推送
     / 聊天窗口左下角菜单按钮（setChatMenuButton） / 深链 t.me/<bot>?start=<payload>
     面只回答「在哪出现、怎么被点到」。

② 命令 Command    —— 一个功能一个：name / aliases / scope / admin_only / description / flow
     命令只声明「我是谁、谁能用、我的流程是哪条」。
     ★ 不声明入口（published / order / 菜单按钮 / 深链 / 启动落点都归编排）。

③ 流程 Flow       —— 命令的 body。**代码声明**，步骤序列，不可被编排改骨架。
     只有 5 种步骤：Ask / Choose / Show / Call / Done。

④ 话术 Copy       —— 默认文案由**代码**给（写流程那一步时顺带就写了），**编排只写覆盖**（DB）。
     字段 key 固定（见 §3），一个不多一个不少。

⑤ 会话 Session    —— 流程运行态：第几步、已填什么、过期时间、归属谁、**钉住启动时的菜单与发布版本**。
     可序列化、有 TTL、可取消；**必须走运行时**，不许动作自存。
```

**`/start` 不是命令**：它是「面」的触发点。它**没有 flow**，但它触发什么**是编排对象**
（欢迎语 + 后续动作，见 §5.1）。Telegram 没有「默认欢迎消息」——欢迎内容是我们自己发的。

**主页**：一个**单层按钮列表**（不是页面树、没有子页）。要分类/多屏，就做成一条命令。

**命令不声明入口**：注册了命令，`/xxx` 就能跑（斜杠是天然的底，这是「命令不依赖编排能活」的保证）。
编排只是在此基础上再给额外入口（命令菜单开关与排序、聊天窗口菜单按钮、导航按钮、深链、启动编排）。

## 2. 命令面与按钮（最实质的一条改动）

- **按钮只指向命令（或外链）**：
  - `ButtonBinding::Command { command }` —— 点按钮 = 触发那条命令的流程，由**该命令自己**决定接下来干嘛。
  - `ButtonBinding::Url { url }` —— 外链（如「关注官方频道」），不是页面，不破坏「命令是主体」。
  - **取消 `ButtonBinding::Page`**（页面不是独立概念；屏幕 = 某条命令某一步的渲染）。
  - 变量不是绑定类型：它是命令流程的参数（如 `/search <词>`）；旧模型里 `ButtonBinding::Variable` 不再保留。
- 编排可以**新建导航按钮**（指向命令或外链），但**不能**在某个命令的流程里塞步骤。
- **主页**（`nav_button` 的 `owner_kind = home`）是**单层按钮列表**，不能有子页。
  多屏/分类 → 做成一条命令（`Show` 一步 + 几个按钮）。
- 启动（`/start`）的编排见 §5.1：一个有序列表（欢迎 / 命令 / 主页），不是页面。

```
编排者可做                    不可做
───────────────────────────   ───────────────────────────
改命令/步骤的文案（覆盖）        改步骤数、步骤顺序
加导航按钮（指向命令/外链）       改某步要什么参数、怎么校验
编排主页（单层按钮）           改命令的 effect（读/写/支付/外部）
编排启动（欢迎 + 后续动作）     改 scope / admin_only 的判定
调入口：命令菜单开关/排序、      在命令里声明入口
  菜单按钮、深链、导航按钮       在主页下加子页
```

## 3. 话术（默认在代码里，编排只写覆盖）

**不是**「开发者专门去填一张字段表」。流程里每一步该说什么，写流程代码时本来就在那一步里写着；
系统给这些默认值起固定 key，编排覆盖时按这个 key 指。字段的来源是流程，不是额外表格。

| 字段 key | 默认由谁写 | 编排可改 | 用途 |
|---|---|---|---|
| `command.description` | 开发者（命令声明） | ✅ | `setMyCommands` 的那一行描述 |
| `command.entry_hint` | 开发者（流程入口） | ✅ | 命令入口处 1–2 行提示（属话术，不是入口声明） |
| `step.<id>.title` | 开发者（流程该步） | ✅ | 该步标题 |
| `step.<id>.prompt` | 开发者（流程该步） | ✅ | 该步正文 / 问题 |
| `step.<id>.placeholder` | 开发者（流程该步） | ✅ | 输入框占位（可选） |
| `step.<id>.hint` | 开发者（流程该步） | ✅ | 附加说明（可选） |
| `button.<id>.label` | 开发者（默认） | ✅ | 按钮文字；**编排新建的导航按钮 label 归编排** |
| （不可改）步骤清单 / 跳转 / 校验 / effect | 开发者 | ❌ | 流程骨架 |

默认值在代码里的形状（`CommandCopy`，由流程声明处给出）：

```rust
pub struct CommandCopy {
    pub description: String,               // command.description
    pub entry_hint: String,                // command.entry_hint
    pub steps: BTreeMap<StepId, StepCopy>, // step.<id>.*
    pub buttons: BTreeMap<ButtonId, String>, // button.<id>.label
}
```

**规则**：
- 默认值永远在代码里；编排只存「与默认不同」的覆盖项。
- 覆盖只存差异 → 「撤销覆盖」= 删除那一行，默认值自动生效（不需要备份默认）。
- 覆盖键必须是 `(command, step id or button id)`，且 `step id` 必须属于该命令的 `FlowDef.steps`；
  不认的 key **拒绝发布**（不是静默丢弃），编排者能看见「这句覆盖已失效」（守卫 7、运行时 15）。
- 占位符（`{品牌}` / `{英文}` / `{频道}`）在**渲染时**按会话所属菜单展开，存覆盖时**不展开**——
  否则一个品牌写死「搜搜」，另一个品牌复制过去还是「搜搜」。
- 命令进系统**不改任何编排**，`/xxx` 就能跑出正确结果（因为默认文案齐全）——这是验收判据之一。

**覆盖怎么被消费（2026-12-31 补齐）** —— 之前只有编排页显示覆盖，真实 Bot 回复是代码默认：

| 消费点 | 取法 |
|---|---|
| 命令回复的屏幕（`flow_runtime::screen_for_run`） | `step.<id>.prompt`（空→`title`）> 代码默认；按钮 / 选项 label 走 `button.<id>.label`；结果经 `Brand::expand` |
| `menu-preview`（编排页手机） | 同 `screen_for_run` 的规则（用户改完覆盖立刻在手机里看到）；`menu_id` 从 query |
| `/` 命令菜单（`configure_bot_commands`） | `command.description` 覆盖 > 代码默认；`Brand::expand`。**只在 BOT 启动时推一次**（改完需重启 BOT） |
| 未接上的字段 | `step.<id>.placeholder` / `step.<id>.hint` / `command.entry_hint` —— 编排可存，运行时暂无渲染位置（`Ask` 步的输入提示没画） |

实现：`crates/sousou-bot/src/handlers/flow_overrides.rs`（纯函数：`step_text` / `button_label` /
`command_description`）。菜单 id 走唯一解析链 `menu_id_for`（`BOT → 绑定 → 菜单`），
**不再**用 `pinned_menu_id.unwrap_or(0)`（生产是 None — 旧代码 menu_id 恒 0，覆盖/主页按钮全查不到，同批修）。

## 4. 区分轴：菜单（= 品牌）

同一套命令、同一条流程骨架，绑到不同菜单上的 BOT，看到的就是不同话术与外观。

| 东西 | 放哪 | 不同品牌会不会不同 |
|---|---|---|
| 品牌名 | `menus.brand_name` | 会。BOT 绑不同菜单即不同（`{英文}` 也展开成它，见 `menu-brand-contract.md`） |
| 官方频道 | `menus` 表 | 会。earn 关注任务读「当前 BOT 的菜单」里的频道 |
| 菜单按钮文案 | `menus` 表 | 会。`setChatMenuButton` 按 BOT 所属菜单下发 |
| 命令/步骤/按钮文案 | 默认在代码，覆盖在 `copy_override(menu_id, ...)` | 会。同一条命令同一条流程，A 品牌写覆盖、B 品牌不写走默认 |
| 启动编排（欢迎 + 后续） | `entry(kind = start_flow)`，挂 `menu_id` | 会。A 品牌只欢迎，B 品牌欢迎后直接跑 `/rank` |

默认文案里的占位符（`{品牌}` / `{英文}`（= brand_name）/ `{频道}`）使「不同品牌不同样式」**不一定需要每个品牌写覆盖**；
覆盖只用来改措辞，不用来改品牌名。

```
命令 = 同一个（注册表里一条）
流程 = 同一条（代码里的步骤/跳转/校验/effect，编排动不了）
样式 = 按菜单分化（品牌字段 + 话术覆盖 + 编排加的导航按钮 + 编排给的入口 + 启动编排）
```

- **只到品牌，不做入口变体**：同一品牌下，从主页按钮进来和手打 `/search` 进来，看到同一套话术。
  需要「同命令不同入口不同说法」时，做成两个不同命令，不把覆盖 key 扩成四元组。
- **频道 / 群组的话术跟服务它们的 BOT 的菜单走**：群组和频道不各自再存一套覆盖，
  否则同一品牌在群里和私聊里会漂成两套话术。

## 5. 存储（白纸设计，五张表）

> 枚举取值与 HTTP 接口见 §13；本节只定表形。

先定什么**不进** DB：命令清单、流程骨架、默认文案、主页默认按钮 —— 一个字节都不进 DB
（**代码是唯一真源**）。DB 只记四件事：哪句话被改了、谁加了什么按钮、给了哪些入口、谁走到哪一步。

```
-- 1. 哪句话被改成了什么（只覆盖代码里定义的东西）
copy_override(menu_id, target_kind, target_id, field, value)
  -- target_kind: command | step | button
  -- 撤销覆盖 = 删一行

-- 2. 编排新建了哪些按钮（主页、启动欢迎、命令步骤共用）
nav_button(id, menu_id, owner_kind, owner_id, binding_kind, binding_ref, label, sort)
  -- owner_kind: home | start_welcome | command_step
  -- binding_kind: command | url

-- 3. 编排授予了哪些额外入口（斜杠不进表）
entry(menu_id, kind, ref, published, sort)
  -- kind: command_menu | chat_menu_button | deep_link | start_flow
  -- kind=command_menu 时 ref = 命令名，一行 = 一条命令在命令菜单里的开关/排序（`published` 就指这个）

-- 4. 发布快照
revision(id, menu_id, payload, published_at, published_by)

-- 5. 会话
session(id, menu_id, revision_id, user_id, chat_id, command, step_id, data, status, expires_at)
```

- `menus` 保留 `menu-brand-contract.md` 已冻结的品牌字段（`id / brand_name / official_channel / menu_button`；
  **不设 `brand_latin`**：`latin` 已删，`{英文}` 展开为 `brand_name`）；`bot_menu_bindings` 保留
  （BOT → 绑定 → 菜单 → 品牌解析链不变）。
- **`menus.draft_doc` / `menu_revisions.doc` 的 MenuDoc 快照被本节五张表取代**：`revision.payload` 只快照
  `copy_override` / `nav_button` / `entry` 三张表；MenuDoc 页面树整体删除（§11）。
- **默认主页写在代码里**（搜索 + 几条常用命令按钮）；数据库里一条 `nav_button(home)` 都没有时用它
  → 空库启动也能用。
- 会话钉住启动时的 `menu_id + revision_id`：用户走到第 3 步时编排者发布了新文案，不能半路换词，
  整条流程按启动时的快照走完。
- 草稿与发布分离：草稿可乱改；**发布 = 把前三张表当前值拍成快照**；回滚 = 指向旧 revision。

| 决策 | 收益 |
|---|---|
| 代码是真源 | 删掉全部覆盖，系统照常跑 |
| 覆盖只存差异 | 撤销覆盖=删一行，不需要「恢复默认」逻辑 |
| 主页退化成单层按钮表 | 没有「页面」这个独立概念，流程不会藏在数据里 |
| 草稿/发布分离 | 编排可以乱试，发布原子生效，回滚无痛 |
| 覆盖带 `menu_id` | 一个菜单=一个品牌=一套话术，天然支持多品牌 |
| 会话独立且钉版本 | TTL/取消/续跑不污染配置，也不半路换词 |

### 5.1 启动编排（`start_flow`）

`/start` 触发后按**有序列表**执行，列表挂在 `menu_id` 上（按品牌可不同）：

```
start_flow[menu_id] = [ Step, Step, ... ]
每个 Step 三种：
  welcome      —— 发一条欢迎消息（文案 + 键盘按钮）
  command(N)   —— 跑某条命令的流程
  home         —— 打开主页（`nav_button(owner_kind = home)` 的单层按钮列表）
```

| 想要的 | start_flow |
|---|---|
| 只触发欢迎 | `[welcome]` |
| 欢迎 + 命令菜单（欢迎那条消息里带按钮，点按钮跑 `/rank`） | `[welcome(键盘按钮: /rank)]` |
| 欢迎 + 直接把命令跑出来（不用点，跟手打 `/rank` 一样） | `[welcome, command(rank)]` |
| 默认（旧「启动落点=主页」） | `[home]` |

**规则**：
1. `welcome` 最多一条且必须在最前；`command` / `home` 按列表顺序执行，前一步发完再跑下一步。
2. 欢迎消息的键盘按钮 = `nav_button(owner_kind = start_welcome)`，绑定仍是 `Command` / `Url`，不新增类型。
3. `command(N)` 跑的是 `/rank` 的**同一条 flow、同一套渲染**；命令不知道自己是启动带起来的，
   守卫 9（同一 `ActionId` 不得两份实现）保证启动版和手打版不可能各写一套。
4. **深链参数优先**：`t.me/bot?start=ref_123`（归因）等带 payload 的 `/start` 走各自逻辑，
   不吃 `start_flow`；只有**裸 `/start`** 走 `start_flow`。
5. 发布时校验：`command` step 必须存在、`scope = bot`、`admin_only = false`
   （`/start` 是私聊触发，选群命令会被拒）；不合法 → 拒绝发布，编排页标灰写原因。
6. 启动序列 = **一条 session**（同一条 run），整段钉同一个 `menu_id + revision_id`（§5、§13.2.1）。
7. 输入框命令菜单（`setMyCommands`）是独立的另一个入口开关，**不混进 `start_flow`**——
   那是 TG 界面，不是消息。

### 5.2 数据迁移口径

- 138 页 / 387 按钮**不迁**（导出一份只读 JSON 存档）；旧 `menu_revisions` 历史不迁。
- 迁：品牌名、官方频道、菜单按钮、`bot_menu_bindings`（就几行；`menus` 结构沿用 `menu-brand-contract.md` 冻结的迁移）。
- 待处理会话清空，用户重按一次。
- 旧自定义文案：一次性脚本只认能对上「命令 + step」的，对不上就丢；新默认文案已覆盖大多数。

## 6. 三层约束力

**编译期**
1. `CommandSpec.flow: FlowId` 必须在流程注册表里（写错 → 启动失败）。
2. `ActionEnv` / `CapabilityContext` 里没有 `Message` / `CallbackQuery` / `chat_id` / `message_id`
   （想碰 Telegram 就写不出来；需平台能力就开一个中性端口）。
3. 动作必须声明 `ActionEffect`（Read/Write/Payment/External）；`preview` 模式下
   Payment/External **运行时拒绝**。
4. `ActionOutcome` 是中性结果（`Data / Url / Text / Page / Notice / NoticeThenPage /
   ReplaceText / DirectMessage / Refresh / Ack`），**不能**返回「我要发什么消息」这种形状；
   能力层（`features/`）不得生产 Telegram 专属形状，也不得直接引 `teloxide` 类型
   （守卫 `features_do_not_produce_telegram_shaped_outcomes`）。

**守卫（`core_contract`）**
5. 每条命令必须有一个 `flow`，不得悬空。
6. 每条 `flow` 至少 1 条 scenario 测试（事件序列 → 效果序列）。
7. 覆盖键必须 = 该 flow 已声明的 step id / button id（多一个 key 即 fail）。
8. `scope` / `admin_only` 只在一处声明（不得在别处再写一份）。
9. 同一 `ActionId` 不得被两条命令各写一份实现（唯一实现）。
10. 按钮的 `Command(name)` 必须能在注册表里查到（悬空 fail）。
11. `start_flow` 校验：`welcome` 最多一次且在最前；`command(N)` 存在且 `scope=bot`、`admin_only=false`；
    `home` 最多一次。
12. 禁止回归：`ButtonBinding::Page` 不回来；不放内存会话（`PendingActionSessions` 不回来）；
    不存在「页面」核心类型。

**运行时**
13. 会话只走 `Session`（TTL / 取消 / 跨重启可续 / 钉 `menu_id + revision_id`）；不许动作自己存状态。
14. `callback_data` 只能由运行时令牌生成（64 字节上限由它保证）。
15. 发布前用该 flow 的 `steps` 校验覆盖键；对不上就**拒绝发布**（不是静默丢弃）。
16. 裸 `/start` 走 `start_flow`；带 payload 的 `/start` 优先进各自的深链处理。
17. 变量模板链不回来：`VariableDef` / `VariableTemplate` / `ActionBindingMode` /
    `OrchestrationCatalog.variables` / `features::variables()` / `PageView.body_template`
    已全部退役（2026-12-30）——「流程藏在数据里」的旧形状不许回归。

### 6.1 每条约束挂哪个守卫（不挂守卫 = 只是建议）

> 铁律：**写进 §6 但没有守卫的条目，就是「口头约束」**——本轮已把它列成清单，一条一条补。
> 守卫统一放 `crates/sousou-core/tests/core_contract/`，沿用现有「白名单只减不增 + stale 检查」写法。

| # | 约束 | 守卫函数名 | 文件 | 状态 |
|---|---|---|---|---|
| 5 | 每条命令有 flow、不悬空 | `every_command_has_a_flow` | `command_contract.rs` | ✅ 步骤 1 |
| 6 | 每条 flow 至少 1 条 scenario | `every_flow_has_a_scenario` | 同上 | ✅ 步骤 3 |
| 7 | 覆盖键必须命中 step/button | `copy_override_keys_match_declared_steps` | 同上 | ✅ 步骤 10 |
| 8 | `scope` / `admin_only` 只声明一处 | `command_scope_declared_once` | 同上 | ✅ 步骤 10 |
| 9 | 同一 ActionId 不写两份实现 | `one_action_one_implementation` | 同上 | ✅ 步骤 10 |
| 10 | 按钮 `Command(name)` 必须可查 | `button_command_refs_resolve` | 同上 | ✅ 步骤 10 |
| 11 | `start_flow` 合法（welcome 最前 / command 存在且 scope=bot） | `start_flow_steps_are_valid` | 同上 | ✅ 步骤 2 |
| 12 | 禁止回归（无 Page / 无内存会话 / 无「页面」类型） | `no_page_concept_regression` | 同上 | ✅ 步骤 10 |
| 13 | 会话只走 Session（不许动作自存） | `action_env_has_no_session_state` | 同上 | ✅ 步骤 10 |
| 14 | `callback_data` 只能由运行时令牌生成 | `callback_data_only_via_token` | 同上 | ✅ 步骤 10 |
| 15 | 发布前校验覆盖键（拒绝发布） | 不是守卫：**运行时**，`publish` 接口里 | `console/menu.rs` | ✅ 步骤 8 |
| 16 | 裸 `/start` 走 `start_flow`；payload 优先 | scenario 测试（不是静态守卫） | `tests/` | ✅ 步骤 2 |
| 17 | 变量模板链不回来（`VariableDef` / `ActionBindingMode` / `body_template` 等） | `no_variable_template_regression` | `command_contract.rs` |
| 18 | `copy_override` 必须真被运行期消费（`flow_runtime` / `preview` / `bot_launch` 三处 + `flow_overrides.rs` 纯函数 + `Brand::expand`） | `copy_override_has_a_runtime_consumer` | `command_contract.rs`（2026-12-31） | ✅ 2026-12-30 |
| 1–4 | 编译期四条（flow 注册 / 无 TG 类型 / effect 声明 / 中性结果） | 前两条 = **编译期**；后两条 = scenario + `ActionEffect` 枚举 | — | ✅ 步骤 1–3 |

**怎样算「真的落地」**（三条缺一不可）：
1. 守卫函数**存在**且名字在 `core_contract` 输出里可见；
2. **CI 会跑**：`workspace` job 的 `Architecture guard tests (core_contract)` 步骤已覆盖（无需新 job）；
3. **违规会红**：有 `stale` 检查（白名单只减不增）——修好了忘删白名单也要红。

**`core_contract` 当前 39 条**（2026-12-30 实测：删 1 条 MenuDoc 测试 + 新增 7 条守卫 + 版本号守卫 + 中性结果守卫；同日退役变量模板链：删 1 条 `VariableDef` 测试、删 `producer_requires_data_output` 测试、新增 `no_variable_template_regression` 守卫；同日再退役「命令入口表」旧形状：删 `stage9_contract.rs` 的 1 条 entrypoint 测试，禁词并入 `no_page_concept_regression`）。

## 7. 开发一条命令（7 步）

```
1. 写命令声明 + 默认文案（写流程那一步时顺带写；key 见 §3 的字段表）
   CommandSpec { name, aliases, scope, admin_only, description, flow }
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
   覆盖文案 / 加导航按钮 / 调入口（命令菜单开关与排序、菜单按钮、深链、启动编排）

7. 发布（revision）
   发布前按 flow 的 steps 校验覆盖键
```

**DoD**：`cargo nextest --offline --workspace` 过；该 flow 至少 1 条 scenario（含一个失败分支）；
`core_contract` 不新增白名单；**不改任何编排时 `/xxx` 就能跑对**。

### 说人话版（开发者视角）

- **第 0 步**：想清楚命令名、别名、谁能用、一句话描述。就这些，没有「入口」字段。
- **第 1 步**：拿笔把用户按 `/xxx` 后的**每一屏**写下来（几屏、每屏问什么、每屏按钮去哪）——
  这张纸就是流程，定下就别改形状。
- **第 2 步**：写流程代码时，每一屏该说的话**顺带**写在那一步里；系统把它记成默认文案。
- **第 3 步**：每屏要取的数据走端口（`storage` / `search` / `payment`），不碰 Telegram 对象。
- **第 4 步**：写一串不用启动 bot、不用连 Telegram 的测试（事件 → 断言屏幕/效果）。
- **第 5 步**：在命令表加一行，进系统。编排页立刻能看到这条命令（带默认文案、步骤只读）。
- **第 6 步**：编排者可以改字、加导航按钮、给入口（命令菜单/菜单按钮/深链/启动编排），但动不了步骤。
- **第 7 步**：发布前校验覆盖键是否命中步骤/按钮，对不上拒绝发布。

铁律五条：先写流程再写文案 / 文案按 key 指（默认在流程代码里）/ 默认值必须能独立用 /
只碰端口不碰 Telegram / 必须写不用 Telegram 的测试。

## 8. 代码布局（垂直切 + 依赖分层）

**依赖要分层**（单向、不许跳级）；**目录按域/命令垂直切**（feature-first）。

```
crates/sousou-core/src/flow/       类型面（代码真源，纯数据）
  mod.rs                CommandSpec / FlowDef / FlowStep / CommandCopy / FlowOutcome /
                        ButtonBinding / OwnerKind / EntryKind / SessionStatus /
                        OverrideTarget / OverrideField / StartStep
                        （ActionEffect / EntryScope 复用 crate::action 的，不另造）
  store.rs              五张表的行类型 + CommandFlowStore 端口
  start.rs              start_flow 规则（welcome 最前唯一 / home 最多一次 / scope=bot）
  validate.rs           validate_flow：step id 唯一、next 指向存在、Call 有 action

crates/sousou-bot/src/
  entry/                 收 Telegram update → 解析成（命令 / 回调 / 输入）
    mod.rs               StartPlan（启动编排校验）
    start_flow.rs        start_flow 展开 / 读写 / 发布校验
  commands/
    mod.rs               唯一注册表：一张表列全 25 条（名字/别名/scope/flow；`/start` 不在内）
    help/                一条命令 = 一个目录
      mod.rs             command() + flow() + copy()
    report/              多步命令（Ask → Call → Done）
      mod.rs             command() + flow() + copy()
  flows/                 通用引擎（不含任何具体命令）
    engine.rs            FlowEngine：命令→flow→outcome、next 推进
    runner.rs            多步推进：run_first / advance_after_input / call_port
  session/               会话存取（FlowSessionStore，TTL 600s）
  render/                唯一碰 Telegram 消息/键盘的地方
  ports/                 窄端口 trait（ActionPort）+ PortRegistry + FakePort
```

依赖方向：`entry → commands → flows → ports`；`render` 由 `entry` 调用来发消息；
`flows` 不知道 `render` 存在；管理后台只读命令注册表，只写 DB 的覆盖/按钮/入口/发布。

- 加一条命令 = 加一个目录 + 注册表加一行；删一条命令 = 删目录，编译器立刻告诉你哪还挂着。
- 测试跟流程住一起；守卫好写（「一张表 + 一个目录」仓库里已有先例：
  `CAPABILITIES` + `every_feature_module_is_registered_in_register_all`）。
- 反例（按技术层水平切）：所有 flow 一个文件、所有 action 一个文件、所有文案再一个文件——
  加一条命令改 4 个地方，删的时候漏一处就留孤儿（旧 `/key` 流程散在三处就是这毛病）。

一句话：**目录按概念切，依赖按层管**——不矛盾。

## 9. 现有 26 条命令怎么归位（迁移表，粗排）

| 现在 | 现在 kind | 新模型 |
|---|---|---|
| `/start` | Menu → page | **面**（触发 = 启动编排，见 §5.1），**移出命令表** |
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
新模型下命令表 ≈ 25–30 条（每条都有 flow），主页是唯一能自由加按钮的地方（单层列表）。

## 10. 编排页左侧列改造

现在左列是「页面树」（旧模型把页面当一等公民）。新模型下没有页面，左列变成
**对象选择器 → 命令列表 → 只读流程步骤树**，加两个固定节点（启动、主页）：

```
[ BOT 私聊 ] [ 频道 ] [ 群组 ]        ← 三个选择器 = 对象类型，按 scope 过滤命令
─────────────────────────────
▸ 启动（/start）  落点：[欢迎, /rank]   ← 固定节点，编排启动序列
▸ 主页           单层按钮列表         ← 固定节点，唯一能自由加按钮的地方
▾ /search          群组 · 已发布
    ▾ 步骤 1 选择范围        [文案可改]
        ├ 按钮：搜全部      [label 可改]
        └ 按钮：搜当前群    [label 可改]
    ▾ 步骤 2 输入关键词      [文案可改]
    ▾ 步骤 3 结果            [文案可改]
        └ 按钮：换一批      [label 可改]
▾ /report          私聊 · 未发布
    ▾ 步骤 1 …
```

- **三个选择器 = 按 `scope` 过滤命令**：频道 → `scope=channel`；群组 → `scope=group`（含 `admin_only` 标记）；
  BOT 私聊 → `scope=bot`。**不是**按品牌过滤——品牌由该 BOT/该群所服务的 BOT 绑定哪份菜单决定。
- **命令行上的小标记**表示入口状态：斜杠（天然有，不可关）、命令菜单（编排开关）、菜单按钮（编排设）、
  深链（编排建）。
- **展开命令 = 只读流程树**：步骤、分支、子步骤是代码骨架，不能拖、不能增删；
  树上只有两样能改：该步文案字段、该步按钮。
- **右面板**：选中步骤 → 默认值（灰字）+ 覆盖输入框 + 「恢复默认」（= 删那一行）；
  选中按钮 → 改 label / 改指向（命令 / 外链）/ 排序。
- **启动节点**：欢迎语文案覆盖 + 键盘按钮（`start_welcome`）+ 后续 step 列表。
- **主页节点**：单层按钮列表（`home`），不能加子页。
- **顶栏 = 菜单（品牌）选择器** `[品牌 ▾] [+] [已发布 vN ▾] [发布]`：品牌决定「哪套话术」；
  三个对象选择器只在**同一品牌下**按 `scope` 过滤命令——两者正交（见 §13.4）。
- **中间 = 手机预览（三栏：左树 → 手机 → 右面板）**：选中命令的某一步时，手机显示
  `GET /api/admin/menu-preview?menu_id&scope&command&step` 的屏幕（`{kind:"page", page:{text,
  rows}}`：文案 + 按钮行；Choose 步的选项也渲染成按钮）。没选命令时是引导文案。
  **2026-12-30 补回**：S6-9 重写把这栏漏了（旧编辑器有「手机 + 检查器」三栏），按本节补回。

## 11. 现状拆除与切换顺序

**要删的**

| 现在的东西 | 为什么不能留 | 怎么处理 |
|---|---|---|
| `MenuDoc` 页面树（138 页） | 页面就是流程数据；共用、样板、不可读 | 模型删掉；页面数据不迁；`manual-menu-v5.json` fixture 删掉 |
| `EntryTarget::Page`、`ButtonBinding::Page`、页面注册表、`resolve_effective_menu`、`menu::catalog()`、`v5_runtime` 页面运行时 | 命令指向页面，流程藏在数据里 | 删掉，换 flow 引擎 |
| `commands.rs` 的 `kind = menu/flow/utility`、指向 page/action | 旧模型分类 | 改 `CommandSpec { name, aliases, scope, admin_only, description, flow }`；`published`/`order` 移出命令，归编排 `entry` |
| `PendingActionSessions`（DashMap 内存会话）、`ActionPrompt` 输入缓存 | 重启丢、多实例不一致、动作自存状态 | 删掉，换 `session` 表 + TTL |
| `menu_revisions` 整包 MenuDoc 快照 | 快照的是页面树 | 删表重建，只快照「覆盖 / 导航按钮 / 入口（含 start_flow）」 |
| 后台页面树编辑器（左树 138 页、右面板改页面） | 和旧模型绑死 | 删掉，换 §10 的编辑器 |
| `bot_menus` 旧接口 | 已声明不保留 | 删掉 |
| `/start` 在命令表里的那条 | 它是「面」不是命令 | 从注册表移出，触发走 §5.1 的启动编排 |

**要留的（只留三类）**
1. **品牌配置**：`menus`（`brand_name / official_channel / menu_button`）+ `bot_menu_bindings` 原样保留
   （按 `menu-brand-contract.md` 已冻结的形状，不新增/不改字段）；BOT → 绑定 → 菜单 → 品牌解析链不变。
2. **业务逻辑**：提交、举报、群管、广告 7 步状态机、搜索、支付——代码保留，换入口
   （从「action 返回 Page」变成「flow 某一步调端口」）。
3. **渲染机制**：结果区局部刷新、`mi:` 令牌、`v5p:` 分页、body 模板——保留，但解除对 MenuDoc
   页面/按钮表的依赖，屏幕由 flow 的 Show 步骤现场生成。

**切换顺序（地基优先 → 启动/主页 → 一条一条加命令 → 收尾）**

> 原则：**先把地基建好，再一次只加一条命令**。每一步都能单独跑、单独验、单独回退；
> 中途出问题能一眼定位到「是这一步的哪条命令」。这同时是「当新程序员」的演练：
> 每加一条命令就是把 §7 的 7 步真走一遍。

| # | 步骤 | 验收 |
|---|---|---|
| 0 | 冻结 + 打 tag `pre-command-subject` | 旧模型不再加功能 |
| 1 | **地基**：§8 的五块骨架（`entry/ commands/ flows/ session/ render/ ports/`）+ 类型（`CommandSpec` / `FlowDef` / `FlowStep` / `ActionOutcome` / `ActionEffect` / `CommandCopy`）+ 五张表 migration（**0069**：0067 已是 `group_event_daily_index`、0068 已是 `document_reactions`，号会继续涨，开工前先看 `migrations/` 最大值）+ 引擎（跑 flow、管 session）+ 假端口 + 空目录注册表 | **空库启动**；注册表为空也启动；`core_contract` 现 34 条全绿 |
| 2 | **启动 + 主页**（先于任何命令）：`start_flow` 引擎 + `entry` 读写 + `nav_button(home)` 渲染 + 欢迎/主页单层按钮列表 | 一条 `start_flow=[welcome]` 能跑；`[welcome, command(x)]` 结构可跑（用一条占位命令）；§5.1 的 7 条规则有 scenario |
| 3 | **加第一条命令**（挑最简单的，建议 `/help`：单步 `Show`）——走 §7 七步 | 该命令的 scenario（含失败分支）过；`core_contract` 不新增白名单；**不改任何编排时 `/help` 就能跑** |
| 4 | **加第二条命令**（`/report`：多步 `Ask` + `Call`） | 同上；验证「会话在第几步/数据跨步」 |
| 5 | **加第三条命令**（广告下单：7 步状态机，样板） | 同上；验证「多步 + 端口调用」 |
| 6 | **切主入口**：更新处理只走新引擎；**同一次提交**删旧页面运行时、`PendingActionSessions`、`EntryTarget::Page` | 旧代码从编译里消失，不是 feature flag |
| 7 | **把其余命令一条一条加完**（每加一条 = §7 七步；加一条验一条） | 全部走 flow；每条有 scenario（**实测 28 条**：26 旧 + `/withdraw` + `/clone`） |
| 8 ✅ | 后台换编辑器（§10）：命令列表只读 + 覆盖 + 导航按钮 + 入口 + 启动编排 + 发布/回滚 + 预览；删旧 UI/API | 旧编排入口不可达 |
| 9 ✅ | 数据切换（§5.2） | 新库启动即用 |
| 10 ✅ | 清残留 + 加守卫（§6.1 的 8 条） | 禁 Page 概念回归、禁内存会话、每条命令有 flow、每条 flow 有 scenario、空库启动跑通全部命令 |

**为什么不是「先全部迁完再验」**：一条一条加，每一步的 diff 小、能复现、能回退；
真出问题能指到「就是第 N 条命令」而不是「整个迁移」。§6.1 的守卫也按上表时机逐条挂上
（步骤 1 挂 5；步骤 2 挂 11、16；步骤 3 起挂 6；步骤 7 挂 7–10；步骤 10 挂 12–14；步骤 8 挂 15）。

**新程序员验收（每条命令都做一遍，写在提交说明里）**：
- 我走的是 §7 的七步吗？（声明 → 流程 → 端口 → scenario → 进系统 → 编排 → 发布）
- 有没有绕路？（直接改 DB / 在 action 里摸 Telegram / 手工加页面）
- 如果这是一次「新手上手」，我卡在哪一步？那一步的文档/类型/工具够不够？

**回滚**：切换前做数据库备份 + 保留旧版本 tag；不对就部署旧版本 + 恢复备份
（旧数据除新增表没动过）。一次性切换，不是长期并存。

## 12. 不做的事（边界）

- 不在编排页改流程骨架（步骤数/顺序/校验/effect）。
- 不保留 `ButtonBinding::Page`（不恢复「命令指向页面」的旧模型）。
- 不在命令里声明入口（`published` / `order` / 菜单按钮 / 深链 / 启动落点都归编排）。
- 不把 `/start` 当命令（它是面）；不把「输入框命令菜单」混进启动编排。
- 不新增「页面」这个独立概念（屏幕 = 命令某一步的渲染）；主页不做子页。
- 不做「入口变体」覆盖（区分轴只到菜单/品牌）。
- 频道/群组不各自存覆盖（跟服务它们的 BOT 的菜单走）。
- 不为「兼容旧编排数据」留第二套运行分支（一次性迁移）。
- 不迁移 138 页页面树（只导出存档）。

## 13. 接口与枚举（施工用，2026-12-29 补）

> 本节补齐「设计契约 → 施工单」的缺口：**枚举定死、接口定形**。
> 表名/列名见 §5；口径与 §1–§12 一致。实施时形状可微调，但**枚举值不许随手增**。

### 13.1 枚举（定死）

| 枚举 | 取值 | 用在哪 |
|---|---|---|
| `EntryScope` | `bot` / `channel` / `group` | `CommandSpec.scope`（沿用现有） |
| `entry.kind` | `command_menu` / `chat_menu_button` / `deep_link` / `start_flow` | `entry` 表 |
| `start_flow` step 种类 | `welcome` / `command` / `home` | `entry(kind=start_flow)` 的 payload |
| `copy_override.target_kind` | `command` / `step` / `button` | `copy_override` 表 |
| `copy_override.field` | `description` / `entry_hint` / `title` / `prompt` / `placeholder` / `hint` / `label` | `copy_override` 表 |
| `nav_button.owner_kind` | `home` / `start_welcome` / `command_step` | `nav_button` 表 |
| `nav_button.binding_kind` | `command` / `url` | `nav_button` 表 |
| `session.status` | `active` / `done` / `cancelled` / `expired` | `session` 表 |
| `callback_data` 前缀 | `c:`（命令）/ `o:`（`Choose` 选项，`o:<option_id>`）/ `mi:`（结果区令牌）/ `a:`（动作）/ `s:`（搜索分页）/ `t:`（令牌） | 按钮 |

**规则**：
- 枚举集合**唯一来源**是 Rust 枚举（`#[serde(rename_all = "snake_case")]`）；DB 存 snake_case 字符串。
- 新增取值 = 改代码 + 改本节表；**不接受**「先塞一个字符串进去试试」。

### 13.2 `session` 的取值与语义

| 字段 | 约定 |
|---|---|
| `id` | 会话 id（DB 生成）。**「一次交互」= 一条 session（run）**：同一 `(user_id, chat_id)` 只保留一条 `active`；**一次启动编排 `[welcome, command(rank), command(hot)]` 是同一条 run**，不是多条（见 §13.2.1） |
| `menu_id` / `revision_id` | 会话启动时的快照（§5），整条流程按它走完 |
| `user_id` / `chat_id` | `chat_id` 决定在哪个会话里回复 |
| `command` | 命令名（不含 `/`） |
| `step_id` | 当前步骤（step 阻塞等待输入时有意义） |
| `data` | JSON object：该流程已收集的参数（按 step 写入） |
| `status` | `active` / `done` / `cancelled` / `expired` |
| `expires_at` | TTL **沿用现有 `SESSION_TTL = 600s`**（`actions/mod.rs`），过期即按 `expired` 处理 |

- **跨重启可续**：`session` 落 DB（不是 DashMap）；读侧每次按 `expires_at` 判定。
- **取消**：`/cancel` 或新流程启动时置 `cancelled`。
- **不与 `mi:` 令牌混用**：`mi:` 是按钮的短命载荷（24h），`session` 是流程状态；一个会话可被多个按钮指向。

#### 13.2.1 启动序列（`start_flow`）的会话归属

`[welcome, command(rank), command(hot)]` 是**一次触发**（一次 `/start`），**一条 session（run）串起多个 step**：

| 情形 | 做法 |
|---|---|
| `welcome` | 不是命令、不产生 session；发完消息即完（欢迎语是 `entry(kind=start_flow)` 的文案，不是一条 flow） |
| 一条 `start_flow` 里跑完 | **共用同一条 session**：`session.command` = 第一个命令（或 `start`），`data` 跨 step 累积；每条命令都从**同一个 `revision_id` 快照**读（保证整段启动看到的是同一版话术） |
| 启动序列跑到一半就阻塞（某命令在 `Ask` 等输入） | 那条 session 停在该 step；用户回复即续跑；启动序列里**它之后**的 step 不会先跑（顺序语义） |
| 启动序列里有多条命令都没阻塞 | 它们是**同一条 run 里的顺序 step**，不是两段独立会话；`session.step_id` 指向当前跑到的那步 |
| 用户又发了一条 `/xxx` | 旧 `active` 置 `cancelled`，新开一条（与「同一 (user_id, chat_id) 只保留一条 active」一致） |

- **不能**「每条 command 各自一条 session」——那样 `(user_id, chat_id)` 唯一性会打架，且启动序列的顺序语义与「前一步发完再跑下一步」对不上。
- 读侧按 `session.data` 里的时点字段恢复；**`command` 字段只是记录「这条 run 从哪起」**，不影响每个 step 的流程骨架（骨架永远来自代码注册表）。


### 13.3 管理后台 HTTP 接口（替代现有 7 条 menu 接口）

**读（编排页左列）**

| 方法 | 路径 | 返回 |
|---|---|---|
| GET | `/api/admin/commands` | `{commands:[{name, aliases, scope, admin_only, description, flow_id, steps:[{id,title,prompt,placeholder,hint,buttons:[{id,label,binding_kind,binding_ref}]}]}]}`（**只读**，来自代码注册表） |
| GET | `/api/admin/menus` | 保留：`{menus:[{id,brand_name,official_channel,menu_button,published_revision,updated_at}],brand}` |
| GET | `/api/admin/menus/{id}` | `{menu, brand, overrides:[...], nav_buttons:[...], entries:[...], start_flow:[...], revisions:[...], published_revision, bound_bots, affected_bots}` |
| GET | `/api/admin/menus/{id}/revisions` | `{menu_id, revisions}`（保留） |

**写（覆盖 / 按钮 / 入口 / 启动编排）**

| 方法 | 路径 | 请求 | 返回 |
|---|---|---|---|
| PUT | `/api/admin/menus/{id}/overrides` | `{target_kind, target_id, field, value}` | `{ok:true, override}`；**upsert**；`value` 为空 = 删这一行（撤销覆盖） |
| POST | `/api/admin/menus/{id}/nav-buttons` | `{owner_kind, owner_id?, binding_kind, binding_ref, label, sort?}` | `{ok:true, id}` |
| PATCH | `/api/admin/menus/{id}/nav-buttons/{button_id}` | `{label?, binding_kind?, binding_ref?, sort?}` | `{ok:true}` |
| DELETE | `/api/admin/menus/{id}/nav-buttons/{button_id}` | — | `{ok:true}` |
| PUT | `/api/admin/menus/{id}/entries/{kind}` | `{ref, published?, sort?}` | `{ok:true}`（`kind=start_flow` 时 `ref` 是 step 列表 JSON） |
| DELETE | `/api/admin/menus/{id}/entries/{kind}` | — | `{ok:true}` |

**发布 / 回滚 / 预览**

| 方法 | 路径 | 说明 |
|---|---|---|
| POST | `/api/admin/menus/{id}/publish` | `{note?}`；先按 §6 守卫 7/11/15 校验（覆盖键命中、`start_flow` 合法），不合法 → 400 + `{errors:[{code,message}]}`（**拒绝发布**） |
| POST | `/api/admin/menus/{id}/rollback` | `{version_no, note?}`（保留） |
| GET | `/api/admin/menu-preview` | 新语义：`menu_id` + `command` + `step?` + `scope?`（`bot` 默认 / `group` / `channel`）→ 渲染该命令该步骤的屏幕（不传 `command` 时渲染 `start_flow` 首步）。`scope` 决定按哪个对象查命令（`/config` 群组/频道各一条）。**`page_id` / `page_key` / `args` / `region_key` 参数删掉** |
| POST | `/api/admin/bot-simulate` | 保留原样（模拟一条用户消息） |

**删掉**：`POST /api/admin/menus/{id}/draft`（草稿即上面三张表的当前值，不再存整包 doc）、`/api/admin/menus/{id}/brand` 保留（品牌三字段是 `menus` 表的，不动）。

### 13.4 编排页顶栏（§10 的空白补上）

```
[品牌(菜单) ▾] [+]   [已发布 vN ▾]   [发布]
```

- **顶栏 = 菜单（品牌）选择器**（`GET /api/admin/menus` 的 `menus[]`）；选中即当前 `menu_id`。
- **左列三个对象选择器（BOT 私聊/频道/群组）= 按 `scope` 过滤命令**，与品牌选择器**正交**：
  品牌决定「哪套话术」，scope 决定「看哪些命令」。
- 「已发布 vN ▾」点开是历史浮层（回滚）；`未发布更改` 标记 = 当前三张表与 `revision.payload` 有差。
- **自动保存**：覆盖/按钮/入口改动即时 PUT；「发布」只是拍快照（沿用 `menu-brand-contract` 的「无保存按钮」口径）。
