# Bot 菜单编排设计 v3（五件套编辑器 + 能力模块 + Bot 适配器）

> 状态：**设计定稿（2026-12-24）**，尚未实施。取代「全局 `menu_items` 单树」与 v2 的 `menu_profiles / bot_menu_bindings` 多对多方案。
> 范围前提：只有**系统级 BOT**（env 主 BOT + DB 中 `owner_tg_uid IS NULL` 的系统 BOT）拥有自己的菜单；**用户克隆 BOT（子 BOT）是用户资产**，不单独配菜单，自动跟随其「渠道系统 BOT」的已发布菜单。

## 0. 一句话模型

> **系统级 BOT 有一份菜单；菜单是三级按钮树（投放），每个按钮做一件事（动作）；页面由区块与样式组成；规则决定谁可见；发布有版本可回滚；子 BOT 自动跟随它来源的系统 BOT。**

```text
BOT列表「菜单」列（仅系统BOT可编辑）
        │ 1:1
        ▼
bot_menus（draft_doc / published_revision_id）── bot_menu_revisions（版本 / 回滚）
        │ 引用五件套
        ▼
Action 动作 / Block 区块 / Style 样式 / Placement 投放 / Rule 规则
        │ 能力由模块提供
        ▼
CapabilityModuleRegistry（能力模块 + 共享区块 + 动作处理器）
        │ 产出 RenderPlan
        ▼
BotInstanceAdapter（每个系统BOT/子BOT实例：品牌、Token、能力）
BotSurfaceAdapter（Telegram 渲染/回调解析）｜预览 capture｜后续 MiniApp/通知
```

---

## 1. 五件套（编辑器的五个一等公民）

### 1.1 Action（动作 / 目的）

```text
Action {
  action_key      // 稳定短 key；回调只带它（<=64B 约束）
  module_key      // 归属能力模块
  verb            // open_page | run | search | open_url | open_webapp
                  // | copy_text | prompt_input | nav_back | nav_home
  params          // 按 ArgSchema 校验的类型化参数
  confirm         // 是否需要二次确认（危险动作）
}
```

- `open_page(page_key, params)`：打开模块页面；
- `run(capability_action, args)`：执行能力动作（如 `ads.center`、`invite.tiers`）；
- `search(keyword)` / `open_url(url)` / `open_webapp(app, start_param)`；
- `copy_text(text)`（Telegram 原生复制按钮，1–256 字符）；
- `prompt_input(schema)`：先让用户输入再执行（复用现有 `PendingInput` / `ForceReply`）。

系统导航（上一步/返回首页）也在同一 Action 目录里（`nav_back` / `nav_home`），由编排者显式选为按钮动作，不自动注入；详见 §1.4。

不首版引入独立 `ActionPreset` 实体；动作直接挂在节点/区块上，确实出现多处复用时再扩展。

### 1.2 Block（区块 / 内容组件）

```text
BlockInstance {
  block_key       // 区块类型：shared.link_grid / discover.recommendations / ...
  provider_key    // 数据适配器（模块提供；共享区块按需绑定）
  data_params     // 类型化参数（时间窗、条数等）
  style           // 该 block 的 StyleSchema 字段值
  rule            // 可见规则
}
```

共享区块库（跨模块复用）：`text_panel`、`link_grid`、`numbered_list`、`stat_row` / `kv_summary`、`task_list`、`action_row` / `pager_bar`。

模块专属区块：如 `discover.recommendations`、`discover.category_grid`、`ranking.board_list`、`growth.summary`。

### 1.3 Style（样式）

每个区块声明 `StyleSchema`，后台自动生成控件，禁止自由 CSS/JS：

- `columns`（1/2/3；Bot 行宽约束由渲染器映射）
- `max_items`、`show_index`、`show_icon`、`show_subtitle`、`show_description`
- `item_layout`（compact / card / list）
- `title_template`（受现有 body 变量 token 体系约束）
- `button_style`（`default | primary | success | danger`，语义约束见 §6）

### 1.4 Placement（投放 / 位置）

```text
Placement {
  placement_key
  kind             // menu_node | command | chat_menu_button | deep_link
                   // | miniapp_tab | notify_button | rich_msg_button
  surface          // bot | miniapp | notify | widget | admin_preview
  trigger          // inline | new_message | url | webapp
  parent_placement // 仅 menu_node；一级/二级/三级
  order / slot
  label / icon
  target: ActionRef
  style            // 位置级按钮语义色覆盖（可选）
  rule / enabled
}
```

- `menu_node` 最多 **3 级**；**只有叶子（无子节点）才能是执行型 Action**；无下级功能允许在一级直接作为叶子打开模块页。
- `🔙 上一步`（`nav_back`）与 `🏠 返回首页`（`nav_home`）是动作目录里的**系统导航动作**，与其它动作一样由编排者在创建按钮时从动作目标中选择并投放，**不自动注入**。
  - 运行时由页面壳解析目标：`nav_back` 返回来源页面/父节点（父级是根时等同首页）；`nav_home` 回到当前 BOT 的根菜单。
  - `menu_lint`：非根页面没有任何返回/首页出口 → warn（不是 error），并提供「一键补上返回/首页按钮」；根页面放 `nav_back` → warn。
- 后续同一 `ActionRef` 可生成命令、深链 `t.me/<bot>?start=...` / `startapp`、MiniApp tab、通知按钮等投放，不改模型。

### 1.5 Rule（规则）

声明式条件，不做脚本/表达式引擎：

```text
Rule = { all: [ { fact, op, value } ... ] }
fact 固定枚举：user.role / user.is_banned / chat.type / bot.id /
              surface / time.window / rollout.percent
```

默认无规则（所有人可见）。活动/分人群用规则；预览显示“为什么隐藏”。

---

## 2. 能力模块化（CapabilityModule）

### 2.1 模块是能力的唯一拥有者

```rust
pub trait CapabilityModule: Send + Sync {
    fn meta(&self) -> &ModuleMeta;
    fn blocks(&self) -> &'static [BlockSpec];      // 区块 + StyleSchema
    fn actions(&self) -> &'static [ActionSpec];    // 动作定义 + ArgSchema
    async fn handle_action(&self, ctx: &ActionContext, action: &str, args: &ActionArgs)
        -> Result<ActionOutcome>;
    fn default_pages(&self) -> Vec<PageDoc>;       // 默认页面（区块组合）
    fn default_placements(&self) -> Vec<Placement>;
}
```

`ModuleMeta`：`key / title / theme / status(Ready|Planned|Deprecated) / surfaces / requires / version`。
`Planned` 模块统一渲染“筹备中”，不挂空壳。

### 2.2 编译期注册表

- `CapabilityModuleRegistry` 为 `&'static` 静态表；启动/请求期解析，无热加载。
- 派生：后台 `/api/admin/menu-schema`（模块/区块/动作/样式字段）、默认页面/默认投放、主题归属校验。
- 模块只归属一个 `theme`（发现 / 热搜 / 榜单 / 我的 / 赚钱 / 帮助 / 资产 / 克隆 / 营销等）；跨主题放置给 warn。
- 现有 `capabilities.rs` 能力目录最终**由模块派生**，不再手写双份。

### 2.3 适配器职责

- `BlockDataProvider`：返回中立 `BlockModel`，复用 `SearchEngine` / `DiscoveryEngine` / storage；不得直接拼键盘。
- `ActionHandler`：`handle_action` 返回 `ActionOutcome`（`Render(PageRef)` / `Patch(BlockPatch)` / `Toast` / `Prompt` / `Close` 等）。
- 公共壳子统一做：actor/trace/traffic、权限、`answerCallbackQuery`、页面包装、错误提示；模块不直接调用 Telegram API。
- 现有模块迁移清单：`discover`、`hot`、`ranking`、`me`、`earn`、`help`、`assets`（群组/频道管理，`kind` 区分）、`clone`、`ads`。

---

## 3. Bot 适配器化（两层）

### 3.1 BotInstanceAdapter（实例身份）

- 每个 BOT 实例（系统 BOT / 子 BOT）携带：`bot_username`、Token、品牌 `Brand`、启用状态、能力可用性。
- 系统 BOT：`bot_menus` 1:1 绑定自己的菜单。
- 子 BOT：`bot_instances.parent_bot_username` 指向**渠道系统 BOT**；运行时解析父系统 BOT 的当前已发布菜单；无记录/父失效 → 回落主系统 BOT / default。
- 菜单业务代码不按 `bot_username` 写分支；`{brand}`、bot 用户名等从实例上下文解析。

### 3.2 BotSurfaceAdapter（Telegram 呈现与回调）

```rust
trait SurfaceAdapter {
    async fn render(&self, plan: &RenderPlan, ctx: &SurfaceContext) -> SurfaceOutput;
    fn parse_callback(&self, raw: &str) -> Option<ActionInvocation>;
}
```

- 输入 `RenderPlan`（标题/正文模板、区块模型、按钮、系统导航），与 MiniApp / 通知 / 预览 / 后续 Widget 平级。
- BotSurfaceAdapter：classic HTML 消息 + inline keyboard；后续 Rich Message 模式复用同一 Plan；负责按钮语义色、`callback_data` 短 ID、`callback_query_mode` 的 `message / inline_message_id` 兼容、立即 `answerCallbackQuery`。
- 后台预览 = 同一个 BotSurfaceAdapter 的 capture 输出（不发 Telegram），可按目标 BOT / 身份 / 草稿或真实数据切换。
- 统一回调：`m:<node_key>`、`a:<action_key>`（8–12 位短 key；参数留服务端按当前版本解析）。发布新版本后旧按钮：key 仍存在 → 按当前节点渲染；不存在/禁用 → toast「菜单已更新」+ 回该 BOT 首页。旧 `m:<hash>:<node>` 仅作外部历史消息短期边界。

---

## 4. 数据与多 BOT 口径

### 4.1 菜单存储

```text
bot_menus
  bot_username PK        // 仅系统级 BOT（含 env 主 BOT）
  draft_doc JSONB        // 五件套文档草稿
  published_revision_id  // 当前线上版本指针
  updated_by, updated_at

bot_menu_revisions
  id, bot_username, version_no, doc JSONB,
  published_by, published_at, note   // 例如「活动·双11」「紧急修复」
```

- 一个系统 BOT 一份菜单；不再有 `menu_profiles` / `bot_menu_bindings`。模板复用 = 复制/导出导入菜单文档。
- 现有 `menu_items` 全局表迁成主系统 BOT 的 `bot_menus` 初始 v1 后移除，不双写。

### 4.2 克隆 BOT 资产口径（与 `docs/sub-bot-contract.md` 同步修订）

- 克隆 BOT 是**用户资产**，与频道/群组同级；`BOT管理 → 克隆BOT` 为资产管理页。
- 列表列（唯一「受益人」列，不再有「来源」列）：**渠道 / 受益人 / BOT / 类型 / 人数 / 功能状态 / 操作**。
  - **渠道** = 母系统级 BOT（克隆渠道，`parent_bot_username`）
  - **受益人** = 克隆用户本人（同时是提交动作的来源；`owner_tg_uid`）
  - **BOT** = 克隆出来的子 BOT 资产（名称 / @username）
  - 类型 / 人数（近 7 天活跃）/ 功能状态（启停、资料对齐、收益状态、profile mode）/ 操作（每日增长、启停等）
- `bot_instances` 新增 `parent_bot_username`：克隆创建成功时写入发起克隆的系统 BOT（`ctx.endpoint.username`，覆盖 Managed Bot 与手动转发 Token 两条路径）；旧数据无该字段时 UI 显示回落主系统 BOT。
- 用户列表 `频道/群组/bot` 的 bot 数量跳到克隆BOT页，按受益人 = 该用户筛选。

### 4.3 系统 BOT 列表「菜单」列

- 系统 BOT 行：显示 `已发布 vN`（有草稿时加 `· 草稿待发布`）+「编排 / 查看」进入五件套编辑器。
- 克隆 BOT 行：只读显示 `跟随 @channel_system_bot`（菜单列可选；至少不在克隆页提供独立编辑）。

---

## 5. 后台五件套编辑器

- **画布优先**：中间手机屏就是主要编辑面；一切「加什么、放哪」都从屏幕右键（触屏为长按）开始；选中后在右侧面板配详细参数。顶部只留全局：系统 BOT / 草稿·已发布切换 / 版本历史·回滚 / 发布；左侧只保留可选的页面大纲/页切换，不再作为主操作面。
- **右键空白屏幕**（主菜单只放 4–6 项，避免一屏几十个目标）：
  - `＋ 添加按钮…`：打开「分类面板」（不是无限嵌套 submenu）：顶部搜索框 + 左侧分类（常用 / 系统导航 / 页面跳转 / 各主题能力：发现、热搜、榜单、我的、赚钱、帮助、资产管理、克隆、营销等）+ 右侧该分类的可添加目标；鼠标悬浮分类即切换，点击目标插入按钮；先核对「插在哪」（按下右键落点：某按钮后 / 新起一行 / 页面末尾）。
  - `＋ 添加区块…`：分类同上（通用区块库 + 模块专属区块），插入当前页面；
  - `页面样式`、`显示规则`、`粘贴`。
- **右键已有按钮**：编辑动作目标 / 编辑样式 / 添加子按钮（未到三级时）/ 在此后插入 / 下方新起一行 / 复制 / 移动 / 删除。
- **右键区块**：编辑数据参数 / 更换区块 / 上移下移 / 样式 / 显示规则 / 删除。
- **右侧面板（五件套属性）**：
  - **Placement**：层级/父级/顺序/触发方式、其它投放（后续命令/深链/MiniApp tab）；
  - **Action**：从动作目标选择器选（按「一级 > 二级 > 三级」路径展示；含 `系统导航：上一步 / 返回首页`）→ 参数表单/确认开关；
  - **Block**：当前页区块列表与数据参数；
  - **Style**：StyleSchema 自动生成控件 + 实时预览；
  - **Rule**：条件行（角色/时间/灰度/BOT）。
- **分类与数量**：TG 知识库对普通 inline keyboard 没有「编辑菜单最多放几项」的硬限制（仅 Rich Message 原生按钮行 1–8/行）；这是编辑器可用性约束——右键一级菜单保持 4–6 项，分类面板每个分类建议 ≤10 项、超出用搜索/滚动；编辑器对单屏按钮 >12 个给 warn 提示（不是 error；可继续但建议分页或拆模块页），并保证「＋ 添加」按钮/快捷键作为右键的等价入口，避免右键不可发现。
- **起步方式**：空白 / 模块默认页 / 模板菜单复制 / JSON 导入导出；新按钮插入后自动选中，移动/布局用拖拽或右键快捷项。
- 发布前 `menu_lint`：深度、叶子执行、模块/动作/参数/样式/规则合法性、重复/跨主题 warn、一屏一个 primary、callback 短 ID 长度、空节点/死路、非根页面无出口 warn；发布需确认影响范围并写审计；紧急发布跳过等待但不跳过校验；支持一键回滚。
- 发布前 `menu_lint`：深度、叶子执行、模块/动作/参数/样式/规则合法性、重复/跨主题 warn、一屏一个 primary、callback 短 ID 长度、空节点/死路；发布需确认影响范围并写审计；紧急发布跳过等待但不跳过校验；支持一键回滚。

---

## 6. Telegram 约束落点（依据本地 TG 知识库）

- `callback_data` 1–64 UTF-8 字节 → 只放短 `node_key/action_key`，参数留服务端。
- Bot API 10.3 起 inline keyboard 支持 `style: primary/success/danger`：每屏最多一个 primary；success 仅确认成功；danger 仅破坏性操作。
- Rich Message 原生按钮行（1–8 个/行、可对齐）与 HTML Widgets（10.4，生产仅私聊、无滚动/网络）作为后续可选 Surface，不进入首期编排能力。
- `callback_query_mode`（Bot API 10.5）支持 `inline_message_id` 到达；BotSurfaceAdapter 两者都读。
- `copy_text` 按钮 1–256 字符；`setMyCommands` / `setChatMenuButton` 后续可由同一 Action/Placement 派生。

---

## 7. 影响面（待实施）

| 层 | 位置 | 内容 |
|---|---|---|
| 领域契约 | `crates/sousou-core/src/menu/*`（新） | `MenuDoc` / `Placement` / `ActionRef` / `BlockInstance` / `StyleSchema` / `Rule` / `RenderPlan` / `lint` |
| 能力模块 | `crates/sousou-bot/src/menu/registry.rs`、`modules/*`、`blocks/*` | `CapabilityModule` trait + 注册表 + 共享区块 |
| Bot 适配 | `crates/sousou-bot/src/menu/surface_bot.rs`、`router.rs` | `BotSurfaceAdapter`、`ActionRouter`、`m:<node_key>`/`a:<action_key>`、系统返回注入 |
| 存储 | `crates/sousou-storage`、`migrations/0061+` | `bot_menus`、`bot_menu_revisions`、`bot_instances.parent_bot_username` |
| 后台 API/UI | `crates/sousou-admin/src/console/{menu,bots}.rs`、`admin/js/views/{bot_menu,bots}.js` | 草稿/发布/回滚/预览/绑定；BOT列表「菜单」列；克隆BOT列改为 渠道/受益人/BOT/... |
| Bot 旧路径 | `crates/sousou-bot/src/{menu,callbacks,pages,capabilities}.rs` | 迁移完后删 `match kind`、`capability_for_page`、手写 schema 与旧 `menu_items` |
| 文档 | `docs/sub-bot-contract.md`、`docs/bot-menu-contract.md`、`docs/admin-navigation.md` | 同步最新口径 |

## 8. 分期实施

- **Phase 1（契约与试点）**：`sousou-core::menu` 五件套类型 + lint；`bot_menus / bot_menu_revisions` + `parent_bot_username` 迁移；`menu_items` → 主系统 BOT v1；`DiscoverModule` 试点（无反馈按钮）+ `BotSurfaceAdapter` golden 对比；`node_key` 回调。
- **Phase 2（编辑器与发布）**：五件套后台编辑器（Placement/Action/Block/Style/Rule）+ BOT列表「菜单」列 + 克隆BOT列调整 + 发布/回滚/审计 + 预览切 BOT/身份；其余模块逐主题迁移。
- **Phase 3（按需演进）**：命令/深链/MiniApp tab/通知按钮投放、活动定时/自动回退、Rich Message 模式、按钮级埋点；不做任意 CSS/脚本规则/每按钮一适配器类/热加载模块。

## 9. 验收样例

1. 系统 BOT A 与系统 BOT B 各有独立菜单，发布 A 不影响 B；
2. 系统 BOT A 的子 BOT（`parent_bot_username=A`）实时跟随 A 的已发布菜单；A 回滚后子 BOT 一起回滚；无父记录旧克隆回落主 BOT；
3. 克隆 BOT 列表列 = 渠道（母系统BOT）/ 受益人（克隆用户）/ BOT（子BOT）/ 类型 / 人数 / 功能状态 / 操作；
4. 编辑草稿不影响线上；发布后旧消息 node_key 仍在则继续响应，删除/禁用才提示更新并回首页；
5. `menu_lint` 拦截深度 >3、叶子带子节点、缺失模块/动作、非法样式/规则、超 64B 回调；
6. 预览切换目标 BOT 与身份时品牌变量与规则正确，不写库/不发 Telegram。
