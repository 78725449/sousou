> 历史文档：其中默认菜单种子、从模板新建及旧页面 key 方案已被 2026-12-25 去模板化实现取代（当前无代码默认菜单）。

# Bot 菜单编排设计 v3（五件套编辑器 + 能力模块 + Bot 适配器）
> **历史文档（已归档为设计过程记录）**：当前最终契约为 `docs/bot-menu-contract.md`（v5）与 `docs/menu-orchestration-v4.md` §10.10；本文中旧 PageDoc 字段、模块默认页/render_page、blocks/page_variables、3 级限制等实现细节均已淘汰。

> 注（2026-12-25）：其中编辑器页面交互条款已被 `docs/menu-orchestration-v4.md` 迭代定盘，冲突处以 v4 为准；未冲突的存储/版本/Token 编辑器/lint/发布回滚仍有效。


> 状态：**已实施（2026-12-24）**。当前实现以 `sousou-core::menu`、`bot_menus` / `bot_menu_revisions`、`CapabilityModule` 注册表、`BotSurfaceAdapter` 与五件套编辑器为准。
> 范围前提：只有**系统级 BOT**（env 主 BOT + DB 中 `owner_tg_uid IS NULL` 的系统 BOT）拥有自己的菜单；**用户克隆 BOT（子 BOT）是用户资产**，不单独配菜单，自动跟随其「渠道系统 BOT」的已发布菜单。

## 0. 一句话模型

> **系统级 BOT 有一份菜单；菜单是三级按钮树（投放），每个按钮做一件事（动作）；页面由区块与样式组成；规则决定谁可见；发布有版本可回滚；子 BOT 自动跟随它来源的系统 BOT。**

```text
BOT管理 → 菜单编排（页面顶部选择系统 BOT）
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
                  // | copy_text | dynamic_var | prompt_input | nav_back | nav_home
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
- `🔙 上一步`（`nav_back`）与 `🏠 返回首页`（`nav_home`）是动作目录里的**系统导航动作**，与其它动作一样由编排者在创建按钮时从动作目标中选择并投放，**不自动注入**；它们不受主题分组限制，**每一级（含根/顶级）的动作目标选择器都始终可选**。
  - 运行时由页面壳解析目标：`nav_back` 返回来源页面/父节点（父级是根时等同首页）；`nav_home` 回到当前 BOT 的根菜单。
  - `menu_lint`：非根页面没有任何返回/首页出口 → warn（不是 error），并提供「一键补上返回/首页按钮」；根页面放 `nav_back` / `nav_home` → warn（冗余，不禁止、不偷偷删）。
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

### 4.3 入口：既有「菜单编排」页面（不新增 BOT 列表菜单列）

- 唯一入口是既有 `BOT管理 → 菜单编排`（`renderBots` / `views/bot_menu.js` 页面），沿用其手机实时预览 + 右侧属性面板 + 右键菜单，不另起页面。
- **系统 BOT 列表不新增「菜单」列**：`系统BOT` 列表保持现有列（BOT / 受益人 / 状态 / 资料 / 活跃用户 / 最后活跃 / 操作）。
- 菜单编排页**顶部全局条**放 `编辑系统 BOT：[@main_bot ▾]`（只列系统级 BOT：env 主 BOT + DB `owner_tg_uid IS NULL` 的系统 BOT）；旁边是当前 BOT 的 `草稿 / 已发布 vN`、`版本历史 / 回滚`、`发布`。切换 BOT = 切换整张画布、草稿、版本与预览身份（使用该 BOT 的 `@username`、品牌变量、能力）。
- 选中的系统 BOT 尚无菜单：中间画布显示空态 `＋ 新建菜单画布` / `从模板新建`；已有菜单则加载它的草稿/已发布。
- 克隆 BOT 不出现在选择器里（不单独配菜单）；其只读跟随由 `parent_bot_username` 指向的系统 BOT 菜单。需要追踪时在 `克隆BOT` 页只读显示 `跟随 @channel_system_bot`。
## 5. 后台五件套编辑器（从「新建菜单」开始）

### 5.1 新建画布与入口

- 入口：既有的 `BOT管理 → 菜单编排` 页面（顶部全局条切换系统 BOT；不新增 BOT 列表菜单列）。
  - 该系统 BOT 还没有菜单：空白画布提供「＋ 新建菜单画布」与「从模板新建」→ 创建草稿，进入根画布。
  - 已有菜单：显示已发布版本/草稿状态 → 进入编辑器默认为**根菜单画布**；草稿编辑不自动改写线上。
- 一个系统 BOT 只有一张**根画布**；内部页（子画布）不是独立文档，而是「某个按钮的内部页」，挂在按钮下、随按钮删除。
- 布局：**顶部全局条**（系统 BOT 选择器 → 发布状态/自动保存 → 预览版本/身份 → 跟随克隆数 → 历史版本 → 发布）｜ **左列 = 当前按钮树（桌面默认显示，窄屏自动收起）** ｜ **中列 = 手机屏画布** ｜ **右列 = 属性面板**；左列、手机、右列同高对齐，手机随窗口高度自适应完整显示，不产生整页翻页。
  - **左列（当前按钮树，只做定位，不做全量菜单目录）**：不再展示全量总按钮树与“X 个按钮”计数；未选中按钮时只显示提示。选中按钮后显示 **祖先路径（标“上级”）→ 当前选中按钮 → 其下级子树**，并可用搜索框过滤当前按钮树；点祖先/子按钮 = 跳到所属页面并选中它。它不维护拖拽排序（排序仍以手机画布/右键为准）。
  - **中列**：唯一画布，真实 BotSurfaceAdapter capture；只显示当前层级页面。
  - **右列**：当前选中按钮/区块/页面的参数面板，新建后自动选中并展示。
- **三区职责（2026-12-24 锁定）**：**手机管视图与创建**（展示当前层级、左键选中/进入/实时预览、右键创建/插入/复制/隐藏/删除/导航）；**左侧管概览**（只显示当前选中按钮的祖先路径与下级子树）；**右侧管编辑配置**（按钮标题、触发方式、动作目标及参数、页面正文/区块、外观、可见规则）。同一操作只保留一个入口，不在右侧重复创建/删除/隐藏/进入内部页动作。
- 创建入口 = **手机屏右键（主）**：右键空白直接新增未配置按钮；右键已有按钮先载入右侧属性面板，再提供结构操作。**不把创建按钮列放进手机屏或覆盖手机屏，不另开组件/分类选择弹窗。**

### 5.2 右键创建按钮（主操作）

- **右键手机屏空白处**（触屏长按）→ 直接 `＋ 新建按钮`：创建按钮对象（未绑定功能）→ 按落点插入（在右键处所在按钮之后 / 下方新起一行 / 页面末尾）→ 自动选中 → 右侧面板立即显示按钮配置。
- **右键已有按钮**：先自动选中并在右侧面板载入该按钮信息，同时给出 `进入内部页（有下级时）` / `加子按钮`（未到三级时）/ `在此后插入` / `下方新起一行` / `复制` / `隐藏按钮（或恢复显示）` / `删除`。复制容器子树时保持子按钮原行布局与隐藏状态。
- **隐藏 = 右键切换**：`enabled=false` 表示运行时隐藏；编辑画布里仍在原行原位以「已隐藏」灰态显示，便于恢复；右侧面板不再提供重复的启用复选框。
- **左侧当前按钮树**：只显示当前选中按钮的祖先路径与下级子树，用来定位/跳转/回到上级；节点创建统一由手机右键完成，左侧不承担全量目录。窄屏由顶部「按钮树」按钮展开/收起。

### 5.3 按钮与功能解耦；右侧面板字段

按钮对象本身只保存 **图标、名称、样式、层级位置（父节点/顺序）**，不绑定具体功能。功能来自右侧面板的：

1. **按钮标题 + 触发方式**：标题输入框自动拆分图标 emoji 与文案；触发方式为内联变化/下条打开。节点面板不再放「启用这个按钮」复选框。
2. **点了之后**：可搜索的分组目标选择器。`按钮行为` 组含 `未选择功能` 与 `进入下级菜单`；其余按主题分组列出当前父级作用域允许的全部目标，目标值按真实参数区分（如热搜时间窗口），Planned 置灰；系统导航常驻。
3. **参数表单**：按所选目标显示参数（能力参数 `args`、搜索关键词、链接、复制/展示文本、动态变量、输入类型）；`更多设置` 收纳外观与可见范围；外观/规则有合理默认。
4. **非配置动作不放右栏**：进入内部页、加子按钮、复制、隐藏/恢复显示、删除统一在手机右键/手机点击/左侧树完成；右侧不重复底部动作条。容器节点的页面标题、正文与内容区块只在「页面设置」（进入内部页后点手机空白）编辑；叶子节点的「目标页面正文」明确提示多按钮共用。

### 5.4 动作目标的层级与动态变量作用域（关键约束）

- **顶级分组锁定**：在一个顶层主题（我的 / 赚钱 / 帮助 / 发现 / 热搜 / 榜单 / 资产管理 / 克隆 / 营销…）的内部页里，动作目标选择器只列**该顶级分组所属模块允许的页面/能力/动态变量**；不能选到别的主题的能力（例如在「我的」页里选不到「赚钱」的能力）。这样从结构上杜绝跨主题按钮。
- **分组内全量可选**：该分组下的**每一个**允许动作/页面都在可选列表里（不只是尚未使用或直接子级），按主题分组展示，带搜索与动作说明。
- **根画布**：允许选所有顶级入口（模块/主题）+ 系统导航；选定进入某个一级入口后，进入其内部页时作用域锁定为该主题。
- **系统导航常驻**：`上一步` / `返回首页` 不受主题分组限制，每一级（含顶级/根）的动作目标选择器都始终可选；根页面选用由 `menu_lint` 给出“冗余/无效”warn，但不禁止、不自动删除。
- **动态变量按钮**：下一步动作选 `动态变量链接` 时，动作目标**只列当前父级模块/页面声明且允许的动态变量**（上级允许范围）；不显示/不可选超出范围的变量，保存时由 Rust 再按作用域校验一次。

### 5.5 点击进入层级与迭代创建

- 编辑态下，**单击手机屏上一个有下级的按钮 = 进入它的内部页**（若为空页就是新建的内部页画布）；路径更新为 `根菜单 › 我的 › 充值`。
- 在该内部页**右键空白**就直接新增空白子按钮；按钮仍含子级就继续点击进入；最多 **3 级**（超过 lint error）。
- 选中/编辑容器按钮自身：点左侧当前按钮树里的该按钮，或右键该按钮先载入右侧面板；叶子按钮单击 = 选中并载入右侧参数；带 `open_page`/`run` 的叶子同时进入实时目标预览，头部显示 `↩ 编排`，内部按钮可继续点（`a:` 能力、链接、`s:` 搜索回调）并可返回。
- 建立容器：新建按钮后，右侧「下一步动作」选 `进入下级菜单`；该按钮即拥有内部页。没有子级/不选容器的按钮为叶子执行动作。

### 5.6 右侧目标选择器与容量

- 目标列表不再以独立分类弹窗出现，全部收在右侧 `点了之后` 的可搜索分组选择器里：按 theme/模块分组、展示中文名与动作+模块说明、按真实参数区分同名变体、Planned 置灰；只在当前父级作用域内列目标，系统导航常驻。
- 右键一级菜单保持克制项数；编辑器对单屏 >12 个按钮给 warn 提示；起步方式：空白（`＋ 新建菜单画布`）/ 从模板新建 / 复制已有系统 BOT 菜单 / JSON 导入导出。
- 起步方式：空白（`＋ 新建菜单画布`）/ 从模板新建 / 复制已有系统 BOT 菜单 / JSON 导入导出。

### 5.7 正文 Token 编辑器与变量（旧版交互对齐）

- 唯一组件 `views/menu_editor/token_editor.js`：`contenteditable` 编辑区 + 不可编辑 `{变量}` 胶囊；配置变量来自系统设置品牌配置（`{品牌}` `{英文}` `{频道}` `{备用}`），动态变量按 `body_vars.dynamic[].templates` 过滤并在文本区下方「＋ 动态变量」弹层中插入；胶囊显示当前实时内容，保存仍为规范 `{key}` 模板并保留 Telegram HTML。
- 适用范围：根欢迎语（`MenuDoc.root_text`）、输入框提示（`MenuDoc.start_hint_text`）、容器内部页正文（`submenu` + `{按钮名}`）、模块页面正文（`page_template_keys` 映射，`PageDoc.body_template` 覆盖，`apply_page_body_override` 统一应用）、Bot 资料页（简介/描述 + 资料名称）与 BotMenuButton 文案（手机底部按钮快速编辑）。
- 模块页面正文保存前校验变量作用域；预览/运行时都复用同一 `RenderPlan.body_template` 元数据，不在前端重算动态数据。
- 根菜单面板 = 第一条根欢迎语（弹性高度）+ 第二条输入框提示（紧凑编辑器）；点击手机头像进入 Bot 资料页编辑，点击底部菜单按钮打开 BotMenuButton 快速编辑。

### 5.8 发布前校验

`menu_lint`：深度 >3、叶子带子级或容器被当叶子执行、模块/动作/参数/样式/规则非法、动态变量越出父级作用域、重复/跨主题 warn、一屏多个 primary、callback 短 key 长度、空节点/死路、非根页面无出口 warn、根页面放入 `nav_back/nav_home` warn；发布需确认影响范围并写审计；紧急发布跳过等待但不跳过校验；支持一键回滚。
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
| 后台 API/UI | `crates/sousou-admin/src/console/{menu,bots}.rs`、`admin/js/views/{bot_menu,bots}.js` | 菜单编排页顶部系统 BOT 选择器 + 草稿/发布/回滚/预览；克隆BOT列改为 渠道/受益人/BOT/...（BOT列表不加菜单列） |
| Bot 旧路径 | `crates/sousou-bot/src/{menu,callbacks,pages,capabilities}.rs` | 迁移完后删 `match kind`、`capability_for_page`、手写 schema 与旧 `menu_items` |
| 文档 | `docs/sub-bot-contract.md`、`docs/bot-menu-contract.md`、`docs/admin-navigation.md` | 同步最新口径 |

## 8. 分期实施

- **Phase 1（契约与试点）**：`sousou-core::menu` 五件套类型 + lint；`bot_menus / bot_menu_revisions` + `parent_bot_username` 迁移；`menu_items` → 主系统 BOT v1；`DiscoverModule` 试点（无反馈按钮）+ `BotSurfaceAdapter` golden 对比；`node_key` 回调。
- **Phase 2（编辑器与发布）**：既有菜单编排页升级为五件套编辑器（顶部系统 BOT 选择器 + 可选左侧结构大纲 + 手机屏画布 + Placement/Action/Block/Style/Rule 属性面板）+ 克隆BOT列调整 + 发布/回滚/审计 + 预览切 BOT/身份；其余模块逐主题迁移。
- **Phase 3（按需演进）**：命令/深链/MiniApp tab/通知按钮投放、活动定时/自动回退、Rich Message 模式、按钮级埋点；不做任意 CSS/脚本规则/每按钮一适配器类/热加载模块。

## 9. 验收样例

1. 系统 BOT A 与系统 BOT B 各有独立菜单，发布 A 不影响 B；
2. 系统 BOT A 的子 BOT（`parent_bot_username=A`）实时跟随 A 的已发布菜单；A 回滚后子 BOT 一起回滚；无父记录旧克隆回落主 BOT；
3. 克隆 BOT 列表列 = 渠道（母系统BOT）/ 受益人（克隆用户）/ BOT（子BOT）/ 类型 / 人数 / 功能状态 / 操作；
4. 编辑草稿不影响线上；发布后旧消息 node_key 仍在则继续响应，删除/禁用才提示更新并回首页；
5. `menu_lint` 拦截深度 >3、叶子带子节点、缺失模块/动作、非法样式/规则、超 64B 回调；
6. 预览切换目标 BOT 与身份时品牌变量与规则正确，不写库/不发 Telegram。
