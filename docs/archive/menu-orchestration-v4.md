> **2026-12-26 前端契约修订**：菜单编排前端方案以 `docs/capability-plugin-plan-2026-12-25.md` §13.6 为准；本文 §1.3 的旧 `页面./按钮./动作./链接.` 前缀、引用/追加回复多页、静态右键分类、变量进右侧、右侧参数层等条款已被替代，相关旧测试描述保留作历史记录。

> **2026-12-25 去模板化更新（优先于本文旧描述）**：应用代码不再保存默认菜单、默认页面、默认正文模板或「从模板新建」；当前基线是后台同一 API 显式导入并发布的人工同构快照 manual-menu-snapshot.json（130 页 / 385 节点 / 236 动作，lint 0 错误（无提醒通道））。文末或下文出现的默认菜单预设/模板蓝图仅作历史记录。

# Bot 菜单编排 v4（页面交互定盘 · 2026-12-25）

> **2026-12-25 最终收口**：§10.8/§10.9 中的 `PageDoc.render_mode`、模块 `default_pages/default_placements/default_actions/render_page`、旧能力菜单渲染函数等过渡实现已全部删除；以 §10.10 为最终实现口径。

> 状态：**页面交互定盘（2026-12-25）已落地实现**：后端 v4 模型、按钮注册库、变量依赖渲染、v4 编排器页面、手机预览与测试均已接入。
> 关系：本文件记录编辑器页面交互，**取代** `docs/menu-orchestration-v3.md` 与 `docs/bot-menu-contract.md` 中冲突的页面交互条款（见 §6）；v3 的存储/版本/系统 BOT 归属/Token 编辑器/lint/发布回滚等未冲突部分仍然有效。
> 最新按钮一级菜单、内联变量依赖、右侧按钮容器与插件声明口径，以 `docs/capability-plugin-plan-2026-12-25.md` §11 为准；本文件 §7 的旧选择器讨论已由 §10 实现说明覆盖。

## 1. 左侧列（已定盘）

### 1.1 顶部渠道标签

```text
BOT    频道    群组
```

- 选哪个标签，左侧只显示该渠道的命令，**中间手机同时切换成该标签对应的界面主题 / UI**（不只是过滤列表）。
- 频道/群组选择器显示该渠道注册的 `kind=menu` 可用命令（当前均为 `/config`）；选择器是扁平文本树选择器（无按钮边框、底色、圆角），不是可执行的动作按钮。切换选择器同步切换命令树、首条命令、当前页面和手机状态。
- 第三个标签固定为 `群组`（不是「群主」）。
- **左列只显示交互菜单命令（`kind = menu`）**：私聊 `/start /help /hotkeys /rank /key /invite /recharge /privacy`；群组 / 频道各为 `/config`。`flow`（`/submit /report`）与 `utility`（`/cancel /stickers /reload /stats /warn…`）不进入左列；命令声明字段与分类规范见 `docs/command-registry-contract.md`。
- 渠道命令页作用域：BOT `cmd:<command>`，频道 `cmd:channel:<command>`，群组 `cmd:group:<command>`；`p:` 子页继承父页作用域，避免 `/config` 等同名命令跨渠道共用同一页。

### 1.2 命令与子树交互

- **点击命令本身**：在中间手机里发送 / 显示这条命令对应的对话流程。
- **点击命令左边的加号**：只展开或收起该命令的菜单树。
- 两种点击职责分开，不得混同；展开/收起不能顺带触发命令，点击命令也不能顺带切换展开状态。
- 默认全部折叠。
- 同层单支展开：展开同层另一个分支时自动收起该同层分支；祖先链保持展开，因此可以从命令逐级展开页面、内部按钮和内部子页，不会因展开下级而收起父级。
- 按钮三视图一致动作：手机按钮与右侧中部按钮行左键打开（复用实时预览动作链）、长按/拖动重排；右键同步在左侧树定位高亮、在按钮行高亮滚动并在右侧下方聚焦该按钮；树节点拖动与按钮行/手机共用同一 slot/order 写入。
- **唯一数据源与选中态**：左侧树、右侧按钮条、右侧面板与手机容器共享 `editorState.doc`（`MenuDoc`）与唯一 `selectedNodeKey`；切页/切节点/切命令/切渠道统一经 `bot_menu.js::setSelection` 同步 `pageKey/command/channel/selectedNodeKey` 并退出 `livePreview/profileOpen/menuButtonOpen`，选页按 `pageCommandKey/pageSurface` 回推命令与渠道。手机容器所有按钮选中统一呈现 `.phone-kb-btn.is-selected`（2px 蓝色描边 `#3ea6e8`）；`/api/admin/menu-preview` 的派生 rows 只按 `node_key` 回指 MenuDoc 作为数据，编排容器剥离 Bot 自渲染的 `✓` 文本，不把它当作编排选中态；真实 Bot `doc_render` 仍自渲染 `✓`，不受容器样式影响。左键激活先同步选中再进入实时预览，实时预览内同页视图切换继续同步 `selectedNodeKey`。
- **特殊组件预览口径**：内联变量组（关键词列表、广告位、资产列表、分享链接等）在右侧按钮条/手机组标签点击时预览其所在页；若该组自身带子页（如分类列表），仍打开子页；单个生成项继续执行自身动作（搜索外链、分类页、榜单翻页等）。交互执行类按钮若有独立结果页则打开结果页，无独立结果页时回退按钮所在页，禁止回退根页；交互搜索直接进入关键词搜索预览；快捷复制/显示文本使用非副作用预览。
- **不设标准动作**：页面不强制包含返回/首页按钮，根菜单放返回按钮也不判为冗余；lint 只校验结构与动作有效性，不再对编排者施加“标准动作”提示。
- **无提醒界面**：lint 只输出阻断发布的硬错误，不输出 warnings；编排页不显示任何提醒栏、提醒条或提醒列表。空内部页、空规则都是合法编排状态。硬错误只在用户发起发布时于发布弹窗列出并阻止发布。
- 手机右键按钮菜单为扁平结构：内联变量 / 视图切换 / 交互执行 / 快捷功能 / 页面入口 / 打开外链 / 返回页面，下方依次 复制按钮 / 隐藏按钮(恢复显示) / 删除按钮；不再有上下左右添加分组与独立进入页面项；在已有按钮上选择创建类默认以它为锚点插到下方，随后可拖动；任何选项选中后递归关闭全部级联菜单。

### 1.3 树的节点命名

左侧树按「对象类型 + 点 + 内部名称」显示，子树分叉沿用同一规则：

```text
页面.欢迎语
按钮.发现
页面.发现
动作.领取奖励
链接.频道主页
```

- `页面.`：页面节点（入口回复页与各级子页面）
- `按钮.`：会引出下一层页面的按钮节点
- `动作.`：执行页面模块能力的叶子节点，以及返回类导航节点
- `链接.`：外部链接叶子节点

示例：

```text
/start
└─ 页面.欢迎语
   ├─ 按钮.发现
   │  └─ 页面.发现
   │     └─ 按钮.影视
   │        └─ 页面.影视
   ├─ 动作.领取奖励
   └─ 链接.频道主页
```

- 左侧任意节点点击，只在手机中定位并高亮；右键打开快捷配置。
- 按钮组作为一个可视节点，不展开数据里的每个关键词或分类。

## 2. 中间手机（已定盘）

### 2.1 手机常显

- 手机保持默认 `9:16` 比例。
- 即使菜单被清空，手机依然存在，只是内部只显示头像、名字，内容区为空白。
- 手机里的组件与 Telegram Bot 界面是同等渲染逻辑（所见即所得：我们看到的菜单就是 Bot 看到的菜单）。
- 在我们没有操作之前，它们不需要被隐藏——手机应常显。

### 2.2 消息流程

- 点击命令后，先出现用户命令气泡；
- 右键命令气泡：`引用回复`；
- Bot 引用回复气泡出现后，右键它：`追加回复`；
- 追加回复不带引用，紧跟在引用回复后按顺序发送，手机里呈类系统提示气泡；
- 每条回复都是一个页面，可以有自己的正文和按钮；
- 回复页面下的按钮和子页面按父子关系挂载，支持任意深度嵌套，左侧树显示真实深度。

### 2.3 空白画布与消息内创建

- 没有消息的空白画布，**不提供**创建按钮、按钮组、文本块的入口。
- 必须先在命令下创建回复消息，得到空白消息 / 页面，然后才在消息内创建内容。
- 右键空白消息区域：显示 `创建按钮`。
- 右键已有按钮：显示四个方向添加入口：

```text
在左侧添加按钮
在右侧添加按钮
在上方添加按钮
在下方添加按钮
```

- 同时保留此前的按钮管理快捷项：复制、删除、移动、外观、显隐 / 可见性、进入或新建子页等；这些由手机右键和左侧树右键控制，右侧面板不做。
- 文本块不是独立控件：正文在页面正文中编辑；动态内容（例如推荐区、热搜词内容等）是页面所属模块提供的动态变量，插入页面正文中使用。

## 3. 右侧面板（已定盘）

右侧只分三部分，**不设页眉、不设页脚、不设分区标题**（以下方括号只用于文档说明，不出现在 UI）：

```text
（页面区，无页眉）
  页面名称
  页面正文（同一份页面内容）
    - 可插入系统变量
    - 可插入动态变量

────────────────────────   ← 按钮标签条（无标题；无按钮时整条隐藏）

（当前按钮区，选中按钮时；无页脚）
  标题
  按类型字段（页面入口只显示标题；打开外链显示链接；返回页面显示返回目标选择器；
             内联变量不进入本区）
```

- 同一概念只保留一个主标题，不重复显示"所属页面 / 当前按钮"之类的页头；内部 `registry_key` 不展示给运营。
- 三个分区各自内部滚动，互不挤占；任何分区不得把整页撑出视口。

### 3.1 上半部分：页面标题 + 正文

- 选中按钮时，上半部分常驻显示该按钮所属页面的标题和正文；
- 选中页面正文时，独立显示同一套页面标题和正文配置区；
- 两处操作的是同一份页面内容，不为每个按钮复制一份正文；
- 页面正文中可插入：系统变量、当前页面所属模块提供的动态变量；
- 内容随插入内容即时反映到手机。

### 3.2 顶层页面与动态变量

- 顶层入口页面没有定义模块；
- 因此顶层页面只有系统变量，即 `品牌名`，没有动态变量可选，也没有模块执行能力；
- 当某个按钮通过 `新消息` / `内联变化` 创建了绑定模块的子页面后，该子页面才有对应模块的动态变量与执行能力。

### 3.3 页面名称权限

- 单独配置的入口页面：可以定义 / 修改自己的页面名。
- 由按钮触发的页面：
  - 页面展示名称由父页面中触发它的按钮那一步决定；
  - 进入子页面后页面名不可修改，子页面只允许修改页面正文及其中的变量内容；
  - 内联子页面直接使用触发按钮名，按钮改名同步；
  - 新消息子页面也在上一步确定名称；
  - 想改名必须回到父页面修改对应按钮 / 上一步配置。

## 4. 右侧面板分界：按钮快捷标签条（本轮新增 · 已定盘）

- 位置：在右侧面板的「页面名称 / 页面正文」区域下方、「当前按钮」区域上方，**新增一行**作为上下两块的分界。
- 内容：该横条内显示已创建按钮的快捷标签。
- 顺序：严格按手机屏幕中按钮的位置——**从左到右、从上到下**；与手机实时联动（新增 / 删除 / 移动 / 改名随之增删、重排、改名）。
- 交互：左键与手机按钮一致打开实时预览并同步选中；右键同步在左侧树定位、按钮行高亮并聚焦右侧「当前按钮」。
- 创建联动：在左侧区域创建了一个按钮以后，右侧该横条内立即增加对应按钮的可点击标签；新创建的页面内按钮自动创建标签并聚焦。
- 按钮组作为一个可视节点，在横条中占一个标签（不展开组内数据项）。

## 5. 已解口径

- 「顶层页面只显示品牌变量」与「全局动态变量可选」的旧冲突：按本轮定盘——**顶层页面只有系统变量**；动态变量来自**页面所属模块**；页面在通过 `新消息` / `内联变化` 选定模块后才拥有动态变量与执行能力。
- v3 的 `TriggerKind(inline / new_message)` + `点了之后` 目标选择器、以及中间稿的 5 项触发（`新消息 / 内联变化 / 执行模块 / 返回到... / 跳转到...`）、按钮类别与触发/目标/动作选择器的组合方式：**进入待定盘**（§7），因为新流程已改为「先往正文插动态变量 → 再创建按钮 → 创建完按钮后再对按钮做选项」。

## 6. 对 v3 契约的取代关系

| v3 条款 | v4 定盘 |
|---|---|
| 左列 = 当前选中按钮树的祖先 + 子树概览 | §1 顶部渠道标签（BOT/频道/群组）+ 命令列（点命令发送、点加号展开）+ 对象前缀树（页面./按钮./动作./链接.），默认全折叠、同命令单支展开 |
| 空菜单时中间画布显示「＋ 新建菜单画布 / 从模板新建」空态（替换手机） | §2.1 手机常显（9:16，头像/名字，内容空白） |
| 右键手机空白直接新建按钮 | §2.3 空白画布不可建控件；必须先有回复消息，在消息内右键 `创建按钮`；已有按钮四方向添加 |
| 右侧面板 = 按钮 / 点了之后 / 更多设置（外观、谁可以看到）+ 独立页面设置 | §3 上半所属页面（标题+正文）+ 下半当前按钮（标题+触发+条件选择器）；§4 分界按钮快捷标签条；外观/显隐/可见性走手机/左树右键 |
| 触发方式只有 内联变化 / 下条打开；`点了之后` 按主题分组目标选择器 | 待定盘（§7），按「先插变量→建按钮→再配选项」的新流程重新设计 |
| 动态变量按模板 `templates` 过滤 | 待定盘：按页面所属模块提供动态变量（§3.2）；具体声明结构与校验见 §7 |

**仍然有效（未冲突部分）**：唯一事实源 `MenuDoc` + `bot_menus` / `bot_menu_revisions`（每系统 BOT 1:1、草稿 + 版本 + 回滚）；克隆 BOT 按 `parent_bot_username` 跟随父系统 BOT；唯一入口「BOT管理 → 菜单编排」，系统 BOT 列表不加菜单列；旧 `menu_items` / 旧 root/hint / 旧 API 退役；`token_editor.js` 唯一实现；`menu_lint` / 发布影响说明 / 回滚；`m:<node_key>` / `a:<action_key>` 回调；能力插件分层与单一来源（`docs/backend-layering-contract.md`）；`docs/body-template-contract.md`（除页面/变量归属被 §3 迭代的部分）。

## 7. 待定盘（下一步讨论，尚未定案）

> 能力插件方向（三层结构、变量声明、按钮类别 6 类、六阶段计划、执行审计）见 `docs/capability-plugin-plan-2026-12-25.md`。

1. **插件能力声明（动态变量 = 能力出口）**：插件注册什么（数据字段、允许动作/触发、字段绑定模板、状态分支、默认布局、上下文要求与降级、权限与风险、预览样例）、消费什么（右键创建菜单、右侧条件选择器、参数绑定、统一执行解析器、预览/MiniApp 共用）；现有 `CapabilityVariable` / `CapabilityButtonTemplate` 如何扩展与关联。
2. **右键「创建按钮」菜单**：系统按钮（基础能力，常驻）+ 正文中已插入动态变量声明的能力按钮；两类如何分组/排序/展示；空白消息、已有按钮四方向等场景的差异。
3. **按钮类别（6 类）与触发/目标/动作选择器的新关系**：创建按钮时选类别还是选能力模板；右侧「触发」保留哪些选项、按类别给什么条件字段。
4. **按钮组**：数据来源变量（可只作按钮数据源、不显示正文）、项模板、布局（每行个数/最多条数）、项动作模板、状态分支、单选/选中态、可视节点与标签条表现。
5. **统一绑定与执行解析器**：参数绑定（字面量/当前项字段/页面上下文）、预览与运行时共用、预览无副作用。
6. **页面所属模块 / 页面来源（入口 / 内联子页 / 新消息子页）在 `MenuDoc` 的字段与校验**、子页面名派生。
7. **动作声明补齐**（动作、参数 schema、权限、确认、幂等、结果落点）与能力目录由插件派生（`capabilities/catalog.rs` 目前仍是手写清单）。
8. **频道作用域命令与能力注册缺口**。

## 8. 仍需确认的极少数点

1. 顶部第三个标签：默认 `群组`（若要写「群主」需单独纠正）。
2. `新消息` 下是否也显示 `模块` 选择器：按「页面必须有模块才有动态变量与执行能力」应显示；新消息页面名称默认取按钮名（与内联变化一致），如需自定义可在触发区加「页面名称」输入。
3. `返回到...` 在左侧树的显示：`动作.返回到...`（选定目标后 `动作.返回到 <页名>`），不新造前缀。

## 9. 最新定盘指针（2026-12-25）

右键「创建按钮」一级菜单、内联变量依赖规则、右侧按钮容器字段、统一按钮注册库口径，已以 `docs/capability-plugin-plan-2026-12-25.md` §11 定盘为准；本文件 §3/§7 中与「命令按钮 / 五项触发选择器 / 内联按钮」冲突的条款按 §11 迭代，代码实现前统一清理回写。


## 10. v4 实现落地（2026-12-25）

### 10.1 核心模型与注册库

- `MenuDoc.schema_version = 4`；`PageDoc` 增加 `module_key / source / command / inserted_variables`（兼容别名 `allowed_variables`）；`PlacementNode` 增加 `source / registry_key / variable_key / template_key` 并移除旧 `trigger`。
- `CapabilityVariable` 增加 `dependencies: Vec<CapabilityVariableDependency>`；依赖声明带 `key / label / default_title / interaction / action / bindings / layout(max_rows)`。manifest 顶层 `button_templates` 已删除，依赖统一挂到变量数据口。
- 新增 `sousou-bot/src/menu/button_registry.rs`：视图切换平铺 6 项、交互执行分组（内联功能/群管功能/系统功能）、快捷功能 2 项、结构按钮 3 项、交互原语（含 `random_refresh`）与变量依赖目录；schema 接口同步下发。
- 热搜/发现能力已将 `关键词列表 / 分类列表 / 随机按钮` 注册为变量依赖，布局分别为 4×10、3×9、单按钮；`random_refresh` 只提供按钮壳，算法由能力动作提供。

### 10.2 运行时与校验

- `surface_bot::append_page_nodes` 允许模块页面在能力渲染行之后追加编排节点；`dependency_render::rows_for_dependency` 渲染关键词列表、分类列表、随机按钮并回填 `node_key`。
- `ActionVerb` 增加 `Refresh`；`NavBack` 支持指定祖先页；`OpenPage` 支持内部页面入口和模块页；预览与运行共用。
- lint 允许 `p:` / `cmd:` / 模块页面承载节点；内联变量节点校验 `variable_key` 必须已在 `page.inserted_variables` 且 `template_key` 非空；页面模板校验新增 `validate_page_template`，允许页面所属模块声明的动态变量。
- 频道标签由 schema 提供 4 个频道管理入口（`/config /reload /stats /report`），不写入 Telegram 命令菜单。

### 10.3 编排器页面

- 重写 `views/bot_menu.js` 与 `menu_editor/{state,phone,context,inspector}.js`：左列渠道标签 `BOT/频道/群组` + 单行连接线命令树（无"命令列"页头）+ 对象前缀树；点击命令发送、加号展开、单支展开。
- 手机 9:16 常显（空菜单保留头像/名称与命令气泡）；引用回复/追加回复消息流；按钮与内联变量组可点击、右键；默认按钮可进入对应模块页。
- 右键一级菜单按定盘顺序：`内联变量 / 视图切换 / 交互执行 / 快捷功能 / 页面入口 / 打开外链 / 返回页面 / 隐藏按钮 / 删除按钮`；内联变量只读取当前页面已插入变量注册的依赖。
- 右侧面板只有三段直接分区：页面区（页面名称 + 页面正文，统一 token 编辑器）→ 按钮标签条（只显示按钮标题，按手机位置从左到右、从上到下换行排列；无按钮时隐藏）→ 当前按钮区（标题 + 按类型字段，无类型徽标/摘要行）；无页眉页脚；内联变量不进当前按钮区。手机内内联变量只渲染按钮网格，不再有组标题容器。
- 默认模板由 `default_menu_doc()` 生成，`/start` 呈现 9 个入口（8 个系统入口 + 克隆 BOT）。

### 10.4 已执行验证

- `cargo check --workspace` 通过。
- `cargo test -p sousou-bot --lib` 通过（含新增按钮注册库顺序/布局、默认模板 lint、内联变量依赖门禁测试）。
- `cargo test --workspace` 通过（记录见 `scripts/runtime/2026-12-25-menu-v4/`）。
- 后台 `admin/js/**/*.js` 全部通过 `node --experimental-default-type=module --check`。
- 本地 UI 回归（Playwright）：默认模板 9 入口、9:16 手机、时间窗/交互执行/快捷功能/外链/页面入口/返回/隐藏、内联变量插入门禁、引用/追加回复、命令树、频道命令、发布 v1，控制台 0 错误。

### 10.5 已知边界（后续深研）

- 群管功能菜单项目前只完成注册与编排；实际群内执行仍依赖群场景/目标参数，后续按动作内核继续接。
- 视图切换 6 项当前映射到热搜时间窗与榜单状态动作，后续其他模块（搜索/视频）接入时扩展声明而不改编辑器核心。
- v4 前端重写时曾丢失的 v3 能力（Bot 资料页、BotMenuButton 左下角按钮快速编辑、实时预览栈与预览身份选择器、手机输入栏/键盘折叠/ReplyKeyboard）已于 2026-12-25 恢复，见 §10.7。
- 默认模块页的 **热搜（hot）与发现（discover / discover.keywords）已迁为 doc-only preset 纵线**（见 §10.8）；榜单/广告/我的/帮助/赚钱/资产/克隆 仍沿用旧 `module.render_page` 按钮行再追加 doc 节点（混合态），下一阶段按 §10.8 的同一模式继续迁移；不得再以硬编码重建旧菜单或长期保留并行路径。
- 路由切换页/命令后预览数据按 `previewPageKey` 绑定，避免上一页的实时预览串到当前页（本轮修复并纳入回归）。

### 10.6 UI 清理（2026-12-25，本轮落地并验收）

- **无页眉页脚**：删除右侧 `bot-inspector-head` / `bot-inspector-actions` / 分区标题与类型摘要行；右侧只保留 `menu-inspector-page`、`menu-button-strip-wrap`、`menu-inspector-button` 三段直接子区，各自内部滚动。
- **按钮组无标题容器**：手机内 `inline_variable` 与模块预览中的内联变量直接渲染 `.phone-kb-row` 按钮网格，删除 `.phone-inline-group` / `.phone-inline-group-head` 及对应 CSS。
- **左列树形化**：删除"命令列"标题行；命令树改为单行 26px 行高 + 行内 `▸/▾` 箭头 + 虚线连接线（`.menu-tree*`），点击行只定位/高亮，只有箭头负责展开/折叠；右键页面节点打开创建按钮菜单。
- **标签条精简化**：只显示按钮标题（不重复显示按钮类型），按手机按钮顺序换行排列，无按钮时整条隐藏；新建/选择按钮时同步聚焦。
- **标签文案去重**：页面入口按钮下方字段统一叫「标题」（其值同时作为页面名），不再与上方「页面名称」重名；不展示内部 `registry_key`、不展示"仅系统变量/N 个动态变量"状态行。
- **视口锁定**：`.main:has(.menu-editor-page)` 固定 `100dvh` + `overflow:hidden`，三栏等高吃满；手机 9:16 完整显示；1366×768、1600×1000、1920×1080 均无页面滚动、无横向溢出。
- **主题一致**：正文 Token 编辑器与变量芯片的颜色改为 `light-dark()` 主题变量（亮色深字、暗色浅字），修复亮色后台下正文/胶囊几乎不可读的问题；`bot-dyn-pop` 深色浮层保留暗色 Token 颜色。
- **预览同步修复**：`refreshPreview` 绑定 `previewPageKey`，切换命令/页面/节点/返回上级时刷新预览，杜绝上一页预览串入当前页。
- **验证**：`scripts/runtime/2026-12-25-menu-v4/qa-menu-ui.js`（20 项全过，0 控制台错误）、`qa-layout.js`（3 个视口全过）、后台 JS 语法检查全过。


### 10.7 手机等价容器 + 命令注册规范（2026-12-25 本轮落地）

- **手机恢复为 Bot 客户端等价容器**：
  - 输入栏完整恢复：真实输入框（Enter 发送走 `/api/admin/bot-simulate`）、键盘折叠/展开按钮（`sousou.bot.keyboard_open`，展开显示 ReplyKeyboardMarkup 行、收起显示表情/麦克风）、附件、左下角 BotMenuButton 胶囊（点击进入按钮文案编辑）、表情/麦克风（Telegram 原生占位提示）。
  - 头部：头像/名称点击进入 Bot 资料页（资料页 + 右侧资料编辑，自动保存 `/api/admin/bot-profile`）；搜索图标聚焦输入框；实时预览时显示 `↩ 编排` 退出按钮与返回栈。
  - 实时预览：模拟发送关键词/命令出真实页面，页面按钮的回调支持 `m:`（节点/内部页/模块页）、`a:`（文档动作键或 `capability:args`）、`s:`（搜索结果翻页），通过 `/api/admin/menu-preview` 与 `/api/admin/bot-simulate` 实现；返回按钮逐级出栈，退出回编排态。
  - 顶部恢复 `预览版本（草稿/已发布）` 与 `预览身份（普通用户/群主/管理员）` 选择器，写入预览请求 `mode/uid/name`。
  - 已存在按钮右键菜单：`在左侧/右侧/上方/下方添加按钮`（子菜单与空白创建一致，插入到相对位置）、`进入页面`、`复制按钮`、`隐藏/恢复显示`、`删除按钮`；创建新按钮默认自动选中并在右侧面板显示。
- **命令注册表规范化**：`CapabilityEntrypoint.kind: CommandKind`（`menu / flow / utility`，默认 `utility`）；`commands::all()` 继续作为唯一聚合投影，`/api/admin/orchestration-schema.commands` 下发 `kind`；左列 `commandListFor` 仅保留 `kind=menu`。规范见 `docs/command-registry-contract.md`。
- **验收**：`qa-phone-commands.js` 18/18（命令过滤、输入栏/键盘折叠、预览身份、右键四方向/复制、资料页、BotMenuButton、实时预览与回调栈）；`qa-menu-ui.js` 20/20；`qa-layout.js` 三视口全部通过；全量 JS 语法检查通过。
- **默认菜单 preset / doc-only**：已在 §10.8 完成 `hot` 热搜页纵线；其余模块按同一模式继续。

### 10.8 热搜纵线：preset → 同构 MenuDoc → doc-only 渲染（2026-12-25 本轮落地）

- **页面渲染来源标记**：`PageDoc.render_mode: PageRenderMode`（`module` 默认 / `doc`）；默认热搜页在模块声明时即 `render_mode = doc`。
- **热搜预设节点（与手工表单产物同构）**：`HotModule.default_placements()` 声明 7 个普通 `PlacementNode`（5 个 `view_switch` 时间窗节点 `hwToday/hw3d/hw7d/hw30d/hw90d`，1 个 `inline_variable` 关键词列表节点 `hwKey` + `variable_key=热搜词列表` + `template_key=keyword_list`，1 个 `back` 返回菜单节点 `hwBack`）；`HotModule.default_actions()` 声明对应 `ActionRef`（`Run hot.window` 带 `args`、`Run search.keyword`、`NavBack root`）。这些节点/动作字段与在编辑器里点选同等控件产生的一致，可选中、可编辑、可发布。
- **doc-only 渲染器**：新增 `menu/doc_render.rs`，`render_doc_page` 只读取 `MenuDoc` 节点 + 能力数据/动作：
  - 正文：`body_template`（空则默认 `hot_keywords`）+ `时间窗`（由 view 参数解析的 `HotWindow`）+ `热搜词列表`（`capabilities::hot::hot_body_text`，复用能力数据而非按钮构造）；
  - 节点：视图切换节点输出 `a:<action_key>` 回调并按当前时间窗追加 `✓`；`inline_variable` 节点经 `dependency_render_with(Some(window))` 输出 4 列关键词网格（URL 搜索深链）；返回节点输出 `a:xhwBack`。
- **统一入口接管**：`menu/router.rs` 对 `OpenPage` / `Run` / `Refresh` 在 doc 页上走 `doc_render`（`Run` 作为视图状态切换重渲染同一页）；`preview_bot_menu_page_view`（`view` 参数）与 `preview_bot_menu_page`、`simulate_bot_message("/hotkeys")`、真实 `/hotkeys` 命令均走同一 doc 渲染；`/api/admin/menu-preview?page_key=hot&view=7d` 与 live preview 回调一致。
- **验收**：`cargo test -p sousou-bot --lib` 120 passed（新增 `hot_page_renders_from_doc_preset_and_window_callback_switches_view`；调整默认文档节点计数测试为 root 9 + hot 7）；`qa-hot-doc.js` 5/5（编辑态/左树节点/实时 `/hotkeys`/点击近七天重渲染 ✓）；原有 `qa-menu-ui.js` 20/20、`qa-phone-commands.js` 18/18、`qa-layout.js` 3 视口全过。
- **尚未完成（下一阶段）**：发现/榜单/广告/我的/帮助/赚钱/资产/克隆等模块页仍走旧 `module.render_page` 按钮行；旧 `capabilities::hot::render_hot_page` 仍留在能力层作为兼容/测试路径但已不再被菜单预览/运行期 `/hotkeys`/回调使用，需在其余模块迁移时一并评估删除。

### 10.9 发现纵线：preset + 视图参数回调（2026-12-25 续）

- **页面与节点**：`discover`、`discover.keywords` 设 `render_mode=doc`；`DiscoverModule` 声明 5 个 preset 节点：`dsRand`（inline_variable `推荐位 / random_button`）、`dsCat`（inline_variable `分类 / category_list`）、`dsBack`（back 返回首页）、`dkWords`（inline_variable `分类关键词 / keyword_list`）、`dkBack`（back 回发现页，OpenPage `discover`）；`discover.keywords` 默认正文模板为 `{分类关键词}`（`page_template_key("discover.keywords") = "category_list"`，编辑器可改）。
- **数据只读能力**：`capabilities::discover::discover_text_vars`（推荐位 + 分类空态提示）与 `discover_keyword_text`（分类关键词文本 + 词表，与发现页分类网格共用同一分类顺序/下标）。
- **数据行回调带参**：`dependency_render_with` 接受 `view`；`random_button` 输出 `a:xdRand:<next_round>`（读当前 view 的 round），`category_list` 输出 `a:xdCat:<idx>`（node 有 action_key 时），非 doc 兼容路径仍输出旧 `a:discover.categories:*`。
- **路由与预览**：`router::handle_action_key_args` / `callbacks::handle_action` 支持 `a:<action_key>:<arg>` 附加参数；doc 页上的 `Run` 且 `target` 为 doc 页时以附加参数作为 `view.args` 打开目标 doc 页（分类 → discover.keywords、换一批 → discover）；live preview 同步解析；`/api/admin/menu-preview` 的 `view` 参数直接传 doc 渲染。
- **验收**：`cargo test -p sousou-bot --lib` 121 passed（新增 discover preset/回调参数测试）；`qa-discover-doc.js` 6/6（编辑态、live `/start`→发现→换一批→分类→返回），0 控制台错误。
- **仍待迁移**：ranking / ads / help / me / earn / assets / clone 及旧能力渲染兼容路径（`render_hot_page`、`render_discover_categories` 等仅剩旧兼容/测试用途，不再被 doc 页使用）。


### 10.10 v5 全量收口：唯一 MenuDoc 渲染与旧路径清零（2026-12-25）

- **数据模型**：`PageDoc` 仅含 `page_key/title/command?/body_template/inserted_variables/enabled` 且拒绝未知字段；旧 `render_mode/blocks/module_key/source/scope_theme/allowed_variables/style/rule` 清除。`PlacementNode` 保留布局与规则/样式字段，`ActionRef` 保留 6 位短 key、模块、verb、目标、参数与确认。
- **模块职责**：`CapabilityModule` 只声明 `meta / manifest / capabilities / actions`；模块文件从 10 个各自带旧 PageDoc/Placement/Action 的状态缩减为薄声明文件。`all_blocks`、`registry.page_variables`、`default_pages_from_modules` 等旧聚合删除。
- **唯一渲染**：`menu/doc_render.rs::render_page` 承担 root/能力页/命令页/内部页全部渲染；`capabilities/menu_data.rs` 只产出正文变量、依赖按钮项（Url / 完整回调 / 动作参数）与声明布局。`dependency_render.rs` 仅为薄封装。能力页不再构造菜单按钮；仅搜索、群设置、互推落地页与广告/充值事务结果页保留独立 `PageView` 输出。
- **默认菜单**：`menu/defaults.rs` 显式构造 46 页 / 176 节点 / 166 动作的纯数据 `MenuDoc`：root 9 入口；hot 5 时间窗 + 关键词；discover 换一批/分类/关键词；ranking 5 页（标签走页面入口，排序/过滤/刷新/分页走视图参数）；help 8 页；me 10 页；earn 6 页；assets 2 页；clone 1 页；ads 10 页。编辑器「从模板新建」保存出同构草稿，无任何硬编码旧菜单字段。
- **动作与真实运行**：`Run` 目标为文档页时按 `view.args` 渲染；视图切换重渲染当前页；`InlineVariable` 依 manifest `interaction` 区分「文档页导航」与「执行能力动作」（`execute_action/input_action`）；真实交互动作交由回调层的 `TgRewardCheck` 执行，`Refresh` 结果重渲染当前页；预览/模拟器/真实命令（`/start /help /hotkeys /rank /invite /recharge /privacy /key`）统一走 `doc_render`。
- **前端**：`state.js` 只保留新 `PageDoc` 字段，加载时剥离旧字段；页面标题只有按钮内部页 `p:` 只读；动态变量目录全局可选，正文同步与内联变量依赖都从 manifest 读取；手机预览行与编辑行均支持页面入口 drill；`bot_menu.js` 预览按文档目标/视图切换/能力动作分流。
- **验收**：`cargo test --workspace` 62 个套件 / 499 passed（Bot 118 passed）；`check-template.js`、`qa-layout.js`、`qa-menu-ui.js` 20/20、`qa-phone-commands.js` 18/18、`qa-hot-doc.js` 5/5、`qa-discover-doc.js` 6/6、`probe-menu-v5.cjs`（46 页 + 9 条命令）全部通过；最终编辑器草稿 46 页 / 176 节点 / 166 动作、lint 0/0、旧字段 0。
