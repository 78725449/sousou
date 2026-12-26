# 命令注册表契约（2026-12-25 定盘）

> 关系：本文件是命令声明的唯一规范；菜单交互见 `docs/menu-orchestration-v4.md`，能力插件与变量见 `docs/capability-plugin-plan-2026-12-25.md`。

> **2026-12-26 分层对齐**：命令注册表是入口唯一实现，只声明命令作用域、目标与展示；API/业务能力的唯一实现是动作注册表。命令与菜单按钮都触发同一动作执行器；菜单编排只引用动作与变量做页面/按钮装配，不实现业务。详见 `docs/capability-plugin-plan-2026-12-25.md` §13。

## 1. 唯一注册点与投影关系

```text
CapabilityManifest（每个业务能力只注册一份，位于 capabilities/*.rs manifest()）
├─ entrypoints[]   命令 / 入口声明（本文件规范）
├─ variables[]     动态变量 + 字段 + 依赖按钮模板
└─ actions[]       动作 / 选项声明
        ↓ 聚合（不写第二份清单）
sousou-bot::commands::all()  ──投影──→ Telegram setMyCommands（published）
sousou-admin /orchestration-schema.commands ──→ 后台命令选择器、左侧命令列（kind=menu）
运行时斜杠命令路由（menu → MenuDoc / flow → 流程 / utility → 即时工具）
```

- **命令不是与动态变量平行的第二套注册表**：它们同属一个能力插件的 manifest。命令是“入口视图”，动态变量是“数据 + 可生成按钮模板的出口”。
- 不新增手写命令清单（`EDITOR_COMMANDS`、模块内命令表一律禁止）；`sousou-bot::commands` 与 `sousou-admin` 只做投影。
- 纯系统命令（`/start /stickers /submit /report /cancel`）写在 `capabilities/system.rs` 的 manifest 中；业务插件把命令声明在自己的 manifest 里。

## 2. 命令声明字段（CapabilityEntrypoint）

| 字段 | 必填 | 说明 |
|---|---|---|
| `command` | 是（为空表示只做页面入口，不是斜杠命令） | 不含 `/`；仅小写字母、数字、下划线；≤32 字符；同一 scope 不重名 |
| `title` | 是 | 展示标题；同时作为 Telegram 命令菜单描述，可含 `{brand}` 占位 |
| `scope` | 是 | `bot`（私聊）/ `channel`（频道）/ `group`（群组） |
| `admin_only` | 否 | 仅 `group` 生效：归群管理而非群成员 |
| `published` | 否（默认 true） | 是否发布到 Telegram 命令菜单（不影响后台编排/路由可用性） |
| `order` | 否 | 同 scope 内的展示顺序 |
| `target` | 是（对 menu/flow/utility 均必须有解析目标） | 指向页面 / 动作 / 流程能力；必须能被注册表解析 |
| `kind` | 是（默认 `utility`，未声明不进左列） | `menu` / `flow` / `utility`，见 §3 |

## 3. `kind` 分类语义（决定是否进入菜单编排左列）

| kind | 含义 | 进左侧命令列 | 例（私聊） |
|---|---|---|---|
| `menu` | 交互菜单命令：打开或对应一个可编排的菜单页/菜单树 | **是** | `/start /help /hotkeys /rank /key /invite /recharge /privacy` |
| `flow` | 多轮输入流程命令：进入“等待用户输入”的状态机，不承载菜单树 | 否 | `/submit /report` |
| `utility` | 即时工具命令：立即执行/回复/清理状态，不承载菜单页 | 否 | `/cancel /stickers`（`/stickers` 当前无实际处理分支，待清理或补实现） |

群组 / 频道分类：

- 群成员（group_member）：`/s /so /msgrank /mygroup /verify` = `utility`；`/report` = `flow` → 左侧命令列为空。
- 群管理（group_admin）：`/config` = `menu`（群设置页）；`/report` = `flow`；其余 `reload/stats/warn/.../del` = `utility`.
- 频道（channel，由 `console/platform.rs` 从 group manifest 投影，`published=false`）：`/config` = `menu`；`/reload /stats` = `utility`；`/report` = `flow`。

规则：

1. 左侧命令列只显示 `scope` 匹配且 `kind = menu` 的命令；`flow` / `utility` 不进入编排树。
2. `menu` 命令必须声明非空 `target`，并且该目标必须能由页面/动作声明解析；无目标不得标 `menu`。
3. 新增或修改命令时只改所属能力 manifest 的 `entrypoints`，并同步更新 `commands.rs` 的分类断言测试；`/api/admin/orchestration-schema`、后台左列、Telegram 命令菜单自动生效。
4. 后台编排不允许创建/删除命令本身（命令是代码声明）；编排的是 `menu` 命令对应的页面与按钮树。
5. 校验门禁（`cargo test -p sousou-bot commands`）：命令名字符集；同 scope 唯一；`menu` 集合与目标非空；`flow` / `utility` 不得标 `menu`。

## 4. 与动态变量 / 按钮模板的关系（同一 manifest）

- 同一插件可同时声明：
  - `entrypoints`：用户从哪个命令/入口进入（`kind=menu` 的进左列）；
  - `variables`：页面正文可插入的动态变量 + 变量依赖的按钮模板（内联变量菜单的选项来源）；
  - `actions`：点击按钮后的动作/选项集合（如 `hot.window` 时间窗、`ranking.board` 榜单切换）。
- 命令的 `target` 与变量的依赖 `action` 指向同一份 `actions`；后台表单/左列/内联变量菜单/执行解析器全部读取同一能力目录。
- 新增能力（复利路径）：只做一次 `manifest()` 注册 → Telegram 命令、后台左列（若 menu）、页面变量、内联按钮模板、动作选择器、校验测试自动获得。