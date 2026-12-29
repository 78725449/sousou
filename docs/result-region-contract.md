# 结果区与菜单交互契约（Stage 9 当前口径）

> 状态：**已实施并通过验收（2026-12-27）**；当前运行基线为 Stage 9。
> 与 Stage 8 文档冲突的条款以本文为准；实施记录见 `docs/archive/stage9-result-region-plan-2026-12-26.md`。
>
> **2026-12-29 起方向被 `command-subject-contract.md` 取代**（「命令是主体」）：本文里「静态菜单跳转仍使用 `ButtonBinding::Page`」「`Page` 只用于打开动态结果页」两条按新契约要改（按钮只指命令/外链，页面概念删除）；结果区刷新 / `mi:` 令牌 / `v5p:` 分页 / body 模板继续保留。实施完成前本文仍描述现状。
>
> 配套文档：`docs/archive/stage9-result-region-plan-2026-12-26.md`（实施清单与验收）、`bot-menu-contract.md`、`command-registry-contract.md`、`body-template-contract.md`。

## 0. 保留原则（不得改坏）

- **动态变量预设宫格是刻意设计，必须保留。** 运营通过手机右键“内联变量”直接创建预设宫格/按钮；MenuDoc 只保存 `ButtonBinding::Variable { variable_key, template_key }`，不把展开后的每个按钮写死进 MenuDoc。
- **动态结果页是刻意设计，必须保留。** 搜索、广告订单、群设置、分类关键词详情等临时交互结果仍由动作返回 `PageView`，不强行搬进 MenuDoc 树。
- **结果区控制不进入 MenuDoc。** “下一页”等由结果区运行时根据结果状态生成，不是页面级按钮，不进入左树，也不进入右侧按钮标签条。
- **不引入通用 Block / Region DSL。** Stage 9 的“结果区”直接复用页面已插入的动态变量，不发明第二套页面块模型。
- **MenuDoc 仍为 `schema_version=5`。** 结果区状态、分页状态、交互令牌均不写入 MenuDoc；不因本契约改动现有 138 页 / 387 按钮快照。
- **禁止旧兼容路径回归。** 不恢复 `m:`、`g:`、`s|`、`nav.start`、`resolve_action_alias` 等旧协议；不为旧回调保留第二套运行分支。

## 1. 结果落点：动作结果必须声明作用范围

动作的成功结果按落点分为四类：

```text
Data { rows, next_inputs? }
 变量生产者返回数据；next_inputs 表示还有下一页

Page(PageView)
 打开或替换为一个完整页面：MenuDoc 页面导航之外的动态结果页

Refresh {
  scope: Body | Region(Option<VariableKey>),
  inputs: Inputs,
  text?: String
}
 只刷新当前 MenuDoc 页的正文结果区或指定变量结果区

NoPage（Toast / Prompt / Ack / Url / Text / EditText ...）
 不改变当前页面结构，只提示、等待输入或执行动作
```

### 冻结规则

1. `Page` 只用于打开动态结果页；静态菜单跳转仍使用 `ButtonBinding::Page`。
2. 页面内筛选、排序、换一批、翻页、开关后刷新必须返回 `Refresh`，不得返回裸 `PageView` 替换整个 MenuDoc 页。
3. `Refresh.scope`：
   - `Body`：刷新当前页面所有正文结果区，页面级按钮不动；
   - `Region(Some(variable_key))`：只刷新当前页指定变量结果区；
   - `Region(None)`：只刷新调用来源的那个结果区（来源由交互上下文提供）。
4. `Region` 刷新只能用于 MenuDoc 来源的调用；`Region(None)` 在无来源结果区时是非法结果，不得静默回退到整页刷新。
5. `Refresh.inputs` 只能覆盖变量生产者已声明的输入；运行时按生产者 schema 校验并合并，不接受未知键、非法类型或非法 Select 值。
6. `Refresh.text` 仅作为可选反馈文本，不改变结果落点。

## 2. 结果区：已有动态变量的运行时作用域

### 2.1 定义

```text
结果区 = 当前页面 + variable_key
```

- 一个已插入页面的动态变量形成一个结果区；
- 同一页面允许存在多个独立结果区（例如发现页的“推荐位”和“分类”）；
- 结果区可以同时提供：正文文本、预设模板宫格、结果区控制（如下一页）；
- 变量仅作为按钮数据源、未进入正文时，仍拥有独立结果区，用于其模板按钮的展开和刷新。

### 2.2 页面壳与结果区

```text
MenuDoc 页面壳
  ├─ 页面标题
  ├─ 固定正文 / 其他变量文本
  ├─ 页面级按钮（MenuDoc authored）
  └─ 结果区（一个或多个）
       ├─ variable_key
       ├─ 运行时输入覆盖（页码/游标/筛选/轮次）
       ├─ 生产者数据（Data）
       ├─ 正文渲染
       ├─ 模板宫格渲染
       └─ 结果区控制（仅声明分页且 next_inputs 存在时显示“下一页”）
```

刷新 `Region` 时只重算该结果区的 producer、正文片段、模板宫格和结果区控制；其他结果区、页面标题和页面级按钮保持原样。刷新 `Body` 时重算所有正文结果区，页面级按钮仍保持原样。

### 2.3 状态归属

- **MenuDoc** 只保存页面结构、正文模板、`inserted_variables`、页面按钮及变量模板引用；
- **结果区状态**（当前输入覆盖、下一页续页令牌）由运行时保存，按 `user_id + page_id + variable_key` 隔离，带 TTL，不写 MenuDoc；
- **领域会话状态**（搜索 qid、发现轮次/已看、游标等）归各领域自己的会话/存储；结果区只持有当前页面的输入覆盖和续页令牌。
- Stage 9 通过统一交互令牌存储承载结果区续页状态（TTL + uid/chat 绑定；载荷携带 page_id / region_key / 合并后的完整 inputs），不新增进程内裸 `HashMap` 作为唯一状态。

## 3. 变量结果与分页

变量生产者返回：

```text
ActionOutcome::Data {
  rows: Vec<Row>,
  next_inputs: Option<BTreeMap<String, Value>>,
}
```

- `rows` 是当前结果区的这一页数据，不是“完整数据后由渲染器静默截断”。
- `next_inputs` 存在即代表有下一页；不存在即没有下一页。不再另设容易漂移的 `has_more` 布尔值。
- `next_inputs` 的键必须是生产者动作已声明的输入字段，类型/Select 值按动作 schema 校验。
- 变量声明增加：`VariableDef.pagination: bool`，默认 `false`。
- 只有 `pagination=true` 且 `next_inputs.is_some()` 时，结果区才生成“下一页”控制。
- 模板布局容量放不下的 `rows` 属于契约错误：运行时必须报告/拒绝，不能静默截断，也不能伪造下一页。
- 点击“下一页”通过结果区续页令牌把 `next_inputs` 合并到当前结果区状态（当前运行时覆盖 + next_inputs），重新执行生产者并只刷新该结果区。

## 4. 交互令牌与回调协议

### 4.1 回调协议收敛

```text
v5p:<page_hash>          MenuDoc 页面导航（保持）
mi:<token>               MenuDoc 交互令牌（新增，替代 r: 与 MenuDoc 直拼 a:）
a:<action_id>[:k=v]      动态结果页内的短动作回调（保留，仅短载荷）
s:<...>                  搜索会话分页（保持）
t:<token>                流量/入群验证令牌（保持）
```

- `r:<hash>` 不再作为独立“当前页刷新”协议存在。
- MenuDoc 页面渲染出的所有交互按钮（普通动作按钮、变量模板按钮、结果区“下一页”）统一生成 `mi:<token>`；不再把业务值直接拼进 callback。
- 动态结果页内部仍可使用短 `a:<action_id>[:k=v]`；其载荷不得超过 Telegram 64 字节限制。若动态结果页也需要来源页或长输入，使用 `mi:<token>`。

### 4.2 令牌载荷

`mi:<token>` 是短随机标识，服务端保存以下两类载荷（统一交互令牌存储，带 TTL 与用户/会话绑定）：

```text
ActionInvocation {
  action_id,
  inputs,
  origin_page_id?,
  origin_region_key?,
  uid, chat_id,
  expires_at,
}

RegionContinuation {
  page_id,
  region_key,
  next_inputs,
  uid, chat_id,
  expires_at,
}
```

- 回调数据只包含短令牌，不包含页面哈希、长关键词、筛选条件或游标，避免 64 字节截断或按钮丢失。
- 令牌必须校验 `uid/chat_id`，过期或失效统一提示重新打开菜单；不能静默 Ack。
- `ActionEnv` 获得中性的来源上下文（来源页、来源结果区）；动作返回 `Refresh` 时据此解析刷新目标。
- 动态结果页若需要“返回来源菜单页”，通过调用上下文提供的来源页信息生成统一的页面回调，不得写死旧别名或自行拼哈希。

## 5. 动作调用方式

`ActionDef` 增加 `binding_mode`（名称可按现有 Rust 风格落地，语义冻结）：

```text
Direct     可直接作为 MenuDoc 普通动作按钮
Template   只能由动态变量模板绑定
Producer   只能作为变量生产者
Internal   只供命令、动态结果页内部按钮或系统流程使用
```

规则：

1. 后台“动作选择器”只列出 `Direct`；
2. `Template` 仅通过“内联变量”的预设模板创建，保留宫格直建体验；
3. `Producer` 只供变量生产，不显示为按钮动作；
4. `Internal` 只能由动态结果页、命令或系统流程引用，不进入普通按钮动作选择器；
5. `MenuDoc::validate` 按 `binding_mode` 拒绝错误绑定；
6. `Direct` 若声明必填输入，必须注册自己的输入处理器（或没有必填输入），否则注册阶段失败；
7. 运行时动态结果页内部回调仍按 action schema 解析，不受编辑器过滤影响。

代表性分类（实施时 41 个动作全部重新分类）：

| 动作 | mode |
|---|---|
| `view.refresh`、`group.settings.open`、成长开关、`earn.*.claim` | `Direct` |
| `wallet.withdraw.request`、`report.create`、`submit.create` | `Direct`（自带输入流程） |
| `search.query`、`ads.order.create`、`ads.keyword.view`、`assets.asset.open`、`discover.category_keywords.open` | `Template` |
| 广告订单查看/支付/充值/编辑、群设置切换、`system.cancel_input` | `Internal` |
| `hot.keywords.query`、`ranking.entries.query`、`discover.categories.query` 等数据读取 | `Producer` |
| `help.tutorial.search_movie` | `Direct`（唯一保留的教程预设动作，不再新增同类固定包装） |

### PageContext 冻结

- `InputSource::PageContext` 与 `VariableInputBinding::PageContext` 从活动契约、变量模板绑定和所有动作声明中移除；
- 来源页/来源结果区只作为运行时 `ActionInvocation` 系统上下文，不是运营可配置的动作输入；
- 若未来出现需要页面数据的真实动作，再以具名输入 + 明确来源引入，不恢复泛化 `PageContext` 占位。

### ActionOutputKind 冻结

`ActionOutputKind` 继续只表达数据载荷形状（`Data/Page/Text/Url/StateChange/None`）；`Toast/Prompt/Refresh` 等 UI 落点由 `ActionOutcome` 表达。`view.refresh` 等定义不得再声明虚假的 `Page` 输出。

## 6. MenuDoc 与动态结果页边界

- **MenuDoc 页面**：可编排、可持久化、进入左树；含页面标题、正文模板、`inserted_variables`、页面级按钮。
- **动作结果页**：动作即时生成的 `PageView`，不持久化、不进入左树；按钮只能使用注册动作、统一页面回调、URL、搜索会话或令牌协议。
- **结果区**：MenuDoc 页面内部的动态变量运行时作用域；可局部刷新，不改变页面身份。

冻结场景：

| 场景 | 结果落点 | 约束 |
|---|---|---|
| 发现页“换一批” | `Refresh(Region(Some("推荐位")))` | 只刷新推荐位；分类文字、分类宫格、返回按钮保留；轮次由发现会话持久化 |
| 发现页“分类列表” | 变量预设宫格 | 保留“内联变量”直建宫格；不改成普通动作按钮 |
| 点击某个分类 | `Page` 动态结果页 | 页面内必须渲染关键词宫格和返回按钮，不能只返回说明文本 |
| 榜单筛选/排序/翻页 | `Refresh(Region("榜单条目"))` | 只更新结果区正文/宫格和下一页控制，页面级按钮不动 |
| 热搜/分类/资产宫格 | 变量结果区 | 预设宫格不变；超过布局容量且无分页数据时不得静默截断 |
| 成长开关 / 刷新当前页 | `Refresh(Body)` | 停留在当前页并刷新正文结果区，不跳 `/start` |
| 搜索按钮 | `Page` 动态结果页 | 由变量模板绑定关键词；长关键词通过 `mi:` 令牌传递 |
| 广告订单 / 群设置 / 互推落地 | `Page` 动态结果页 | 保留动作自有交互页，不强行迁入 MenuDoc |

## 7. 搜索单管线

只保留一套搜索执行服务，统一完成：

```text
输入规范化 → 安全检查 → Engine 搜索 → 搜索任务/qid/归因
  → 搜索页渲染 → 适配器投递
```

以下入口复用同一服务，只在投递层保留差异：

- 私聊/群聊用户直接输入关键词；
- 群内 `/s /so /search`；
- 动态变量模板按钮触发的 `search.query`；
- 后台搜索预览。

禁止继续并存两套请求构造或两套搜索页渲染实现；群内引用、自动删除、编辑/发送方式属于投递适配差异。

## 8. 群管命令与动作调用上下文

### 8.1 命令注册

`commands.rs` 是所有斜杠命令的唯一注册表：

```text
Menu    → Page 目标，进入左侧编排树
Flow    → Action 目标，不进左栏
Utility → Action 目标，不进左栏
```

- 群管治理 `/warn /unwarn /warns /mute /unmute /ban /unban /kick /del` 注册为 `Group + Utility/Flow → Action`；除 `/warns` 外均 `admin_only=true`；
- `/verify`、`/mygroup` 注册为 `Group + Utility → Action`；
- `/config` 保持 `Group + Menu → Page`；
- `/s`、`/so` 注册为 `/search` 的别名（Group 搜索入口），群内搜索与私聊/模板/预览共用 `features/search/service.rs`；
- `/cancel`（私聊与群组）统一路由到 `system.cancel_input`；不再在 `message.rs` 保留业务取消分支；克隆 Token 输入态已从旧 `PendingInputs` 迁入统一 `ActionPrompt`（`bot.clone.token_input`）；
- `/start` 深链/归因/入群验证前置钩子保留为明确网关例外；不得继续向 `message.rs` 添加业务命令分支。

### 8.2 别名与发布

`EntrypointSpec` 增加 `aliases: Vec<String>`：

- 主命令进入 Telegram 命令列表与左侧树；
- 别名只参与路由，不进入左栏、不发布到 Telegram 命令菜单；
- 同一作用域内主命令与别名全局唯一，发布前校验；
- `published` 只控制 Telegram 命令菜单投影，**不再阻断路由**；禁用入口应通过不注册或显式策略表达，不把 `published=false` 当隐藏开关。

### 8.3 中性命令调用上下文

动作调用上下文由 `ActionEnv` 的中性字段承载（不暴露 Telegram 类型；不新增第二套平行上下文结构）：

```text
chat_id
user_id
message_id
reply_to_message_id
command_args
source_page_id?（MenuDoc 来源）
source_region_key?（结果区来源）
```

动作执行环境同时接入：

- `GroupModerationPort`（由 Telegram 适配层实现）：目标消息删除、禁言/解禁、踢出、封禁/解封、警告记录、管理员判断；
- 群管/成员工具动作不直接依赖 `TgBot` 或 `Message`；
- 需要跨会话投递的动作（当前真实消费者 `/mygroup`）使用显式的投递目标（当前聊天 / 私聊用户 / 群聊回退），由 Telegram 适配器发送，不在动作内部直接调 Telegram。

### 8.4 频道策略

- **已实现**：`EntrypointSpec::validate` 禁止 Channel + Action（`channel_action_unsupported`），`handle_channel_post` 不再静默忽略 Action；
- **已实现**：频道命令不发布到 Telegram 命令菜单（`set_my_commands` 仅推送私聊/群成员/群管理员作用域），手动命令路由不受影响（与 `published` 语义分离）；
- **频道页面令牌**：频道帖子由所有订阅者共享，页面渲染以 `uid=0 + 频道 chat_id` 签发令牌；点击时允许 `uid=0` 通配但仍强校验 `chat_id`，实际 `env.uid` 取点击用户。

## 9. 后台编排单一事实源

### 9.1 变量来源

- 动态变量唯一来源：`catalog.variables`（含 `producer_inputs`、`pagination`、模板、布局）；
- 配置变量唯一来源：`schema.body_vars.config`；
- 删除 `schema.body_vars.dynamic`；
- 删除前端 `SYSTEM_VARS` 副本及 `token_editor.js` / `phone.js` 中重复的品牌变量键名、别名、替换表。

### 9.2 预览

- `MenuPreviewButton` 增加稳定来源标识：`button_id`；变量展开按钮附带 `region_key`、`template_key`、`row_index/item_key`（有需要时）；
- 手机端直接按服务端预览 rows 渲染，不再通过 callback 反推按钮；
- `MenuPreviewOutcome` 增加区域刷新结果：预览 `Refresh` 时，手机只更新对应结果区，页面上下文、选中按钮、左树位置不变；
- 预览与 Bot 继续共用 `runtime` + `ActionRegistry`，预览只允许零副作用读。

### 9.3 渲染与控件

- 统一为一个状态提交后的渲染调度器；局部刷新优化可保留在内部，不再让事件处理函数手动组合多个 `rerenderXxx`；
- 删除 `renderButtonStripOnly` 薄封装、无调用者的 `showContextMenu`、重复 `replaceChildren`；
- 结果区生成的“下一页”不进入左树和右侧按钮标签条；右侧按钮区仍只显示 MenuDoc authored buttons。

## 10. 目录、权限与清理

- `sousou-bot/src/capabilities/` 改名 `result_views/`，只保留动态结果页和数据展示构造；
- `capabilities/group.rs::apply_setting_action` 等状态变更移回 `features/group/` 领域动作；
- `assets.asset.open` 增加资产归属/管理员校验；`group.settings.toggle` 不允许缺少权限端口时绕过检查；
- 清除 `CAPABILITY_KEY` 等旧命名残留和过时注释；
- `help.tutorial.search_movie` 保留为显式 `Direct` 预设动作，不新增同类固定包装动作。

## 11. 冻结的非目标

- 不把动态变量预设宫格改成逐个固定按钮；
- 不把搜索、广告、群设置等动作结果页强行改成 MenuDoc 页面；
- 不向 MenuDoc 写入结果区状态、分页状态或交互令牌；
- 不引入任意块/布局 DSL；
- 不恢复 `PageContext` 占位输入；
- 不恢复旧导航动作、旧别名或 `r:` 双轨刷新。

## 12. 生效状态

Stage 9 已按本契约实施并通过 `docs/archive/stage9-result-region-plan-2026-12-26.md` 的验收门禁（workspace 测试、JS 检查、后台编排 Playwright 回归均通过）；本文与当前代码一致，为当前运行口径。
