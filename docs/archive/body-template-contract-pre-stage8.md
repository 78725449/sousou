> **2026-12-25 去模板化更新（本文旧字段描述已过时）**：ody_vars.rs 不再保存页面默认模板、	emplates 映射、page_template_key(s)、ody_templates 或 ody_template_default/key；正文只来自 MenuDoc.root_text、MenuDoc.start_hint_text、PageDoc.body_template，动态变量按 manifest + 页面 inserted_variables 解析。详见 docs/bot-menu-contract.md。

# 页面正文 Token 模板契约（Body Vars / Token Template）

> 2026-12-18 锁定，2026-12-24 按 v3 菜单模型对齐。唯一实现：`crates/sousou-bot/src/body_vars.rs`；后台编排复用同一契约。

## 1. 模型

页面正文 = **可编辑文案** + **不可编辑变量 token**（不是固定 Body Blocks，也不是整段自由文本覆盖）：

- **配置变量**（`BodyVarKind::Config`，全局可用，来自系统设置 → 品牌配置）：
  `{品牌}`（brand.name）`{英文}`（brand.latin）`{频道}`（brand.official_channel）`{备用}`（brand.backup_bot）。
- **动态变量**（`BodyVarKind::Dynamic`，由页面渲染器按当前实时数据填充）：如 `{时间窗}` `{热搜词列表}` `{榜单条目}` `{用户昵称}` `{营销余额}` 等，每个变量在 `DYNAMIC_VARS` 中登记 `key / label / description / templates`，只在所属模板页面出现。
- 模板以规范 `{key}` 字符串保存（v3：`MenuDoc.root_text`、`MenuDoc.start_hint_text`、`PageDoc.body_template`、Bot 资料模板）；英文别名 `{brand}/{latin}/{channel}/{backup}` 在解析时归一为中文变量。
- 一次扫描渲染：`resolve_template(template, brand, vars)` 先查配置变量再查动态变量；未知 `{...}` 原样保留（但保存校验会拒绝未知变量）。
- 作用域校验：`validate_template(template, template_key)` — 配置变量全局合法，动态变量必须属于该模板 key；后台 `POST /api/admin/bot-menu/{bot}/draft` 与 `publish` 保存前统一调用，非法返回 400。
- 模块页面 key 与正文模板 key 的对应关系由 `page_template_key()` 唯一维护，并通过 `/api/admin/orchestration-schema` 的 `page_template_keys` 下发给编辑器。

## 2. PageView 与唯一渲染

`PageView` 增加：

```rust
pub struct BodyTemplateMeta {
    pub key: String,                                // root / start_hint / submenu / hot_keywords / 各页面模板 key
    pub default_template: String,                   // 内置默认模板
    pub template: String,                           // 本次实际使用模板（页面/节点覆盖优先）
    pub vars: BTreeMap<String, String>,             // 本次动态变量值（HTML 安全）
}
pub body_template: Option<BodyTemplateMeta>
```

- 页面渲染器构造 `vars` 并调用 `view_support::tpl_view(ctx, key, vars, rows)`（渲染器位于 `capabilities/*` 各能力插件）；模板与变量由 `body_vars::default_template(key)` 统一提供，动态变量清单由各插件 manifest 的 `variables[].templates` 聚合派生。
- `RenderPlan.body_template: Option<RenderBodyTemplate>` 在 `menu/registry.rs::page_plan` / `surface_bot.rs` 保留模板元数据；`BotSurfaceAdapter::render` 原样回填到 `PageView.body_template`，Telegram / 后台预览 / 后续 MiniApp 读取同一结果。
- `surface_bot::root_plan / internal_page_plan` 分别从 `MenuDoc.root_text` 与 `PageDoc.body_template` 解析正文并附模板元数据；`start_hint_text` 从 `MenuDoc.start_hint_text` 解析。
- 模块页面正文覆盖：`surface_bot::apply_page_body_override(plan, doc, page_key, brand)` 只在 `PageDoc.body_template` 非空时替换 `meta.template` 并用同一 `meta.vars` 重新解析，**不覆盖动态数据与按钮**；运行时路由与预览统一调用。
- `preview_bot_menu_root`：返回 `{ text, rows, menu_button, hint_text, body_template, body_template_default, body_template_key: "root", body_vars }`；`hint_text` 由 draft/published 对应的 `MenuDoc.start_hint_text` 解析。
- `preview_bot_menu_node / preview_capability / simulate_bot_message`：返回 `body_template / body_template_default / body_template_key / body_vars`（`body_vars` 含配置变量与当前页面动态变量及其实时值；模块页面的动态变量现在可直接回填）。
- `admin_orchestration_schema` 下发：`body_vars: { config, dynamic }`（dynamic 含 `templates` 作用域）、`body_templates: { key: 默认模板 }`、`page_template_keys: { page_key: template_key }`。

## 3. 默认模板清单（模板 key → 动态变量）

| 模板 key | 默认正文要点 | 动态变量 |
| --- | --- | --- |
| `root` | /start 第一条欢迎语（仅 3 段，不含输入框提示） | —（配置变量：英文） |
| `start_hint` | /start 第二条提示：`👇 在输入框发送你想找的关键词` | — |
| `submenu` | `<b>{按钮名}</b>` | `按钮名` |
| `hot_keywords` | `🔥 热搜榜 · {时间窗}

{热搜词列表}` | `时间窗` `热搜词列表` |
| `category_list` | `🧭 发现更多

{推荐位}

选择你感兴趣的类别：
{分类提示}` | `推荐位` `分类提示` |
| `ranking_index` | `{榜单总览}`（当前选中榜单的标题与当前页条目，与 `ranking_board` 渲染一致） | `榜单总览` |
| `ranking_board` | `<b>{榜单标题}</b>

{榜单条目}` | `榜单标题` `榜单条目` |
| `me_overview` | 我的概览（UID/昵称/余额/群频道/待办/建议） | `用户ID` `用户昵称` `营销余额` `联盟余额` `群组数` `频道数` `待办自荐` `待办助力` `增长建议` |
| `me_marketing` | 营销中心（品牌头/余额/活跃统计） | `营销余额` `平台活跃统计` |
| `me_bills` | 历史账单 | `账单列表` |
| `me_recharge` | 请选择存款方式 | — |
| `me_usdt` | USDT 充值（含未配置支付提示） | `充值说明` |
| `me_invite`（含 `earn_invite`） | 邀请好友奖励说明与链接 | `奖励余额` `今日预估收益` `群主收益余额` `邀请链接` |
| `me_growth` | 增长台 | `经营总览` `经营诊断` `下一步建议` |
| `me_report` | 增长报表 | `资产统计` `累计数据` `当前优先` `当前带量前三` |
| `me_recall` | 召回提醒 | `待召回统计` `召回列表` |
| `me_assets_group` | 群组管理 | `资产数量` `资产列表` |
| `me_assets_channel` | 频道管理 | `群主收益余额` `资产数量` `资产列表` |
| `help` | 使用帮助 | `机器人用户名` |
| `help_search` | 搜索教程 | `机器人用户名` |
| `help_index` `help_admin` `help_growth` `help_commands` `help_announce` | 静态文案（含配置变量） | — |
| `earn` `earn_share` | 赚钱首页 / 一键分享 | `邀请链接` |
| `earn_badge` `earn_bio` | 昵称/简介奖励静态文案 | — |

业务逻辑（数据查询、按钮/markup 生成）位于 `capabilities/*` 各能力插件的 `render_*` 函数，只把正文交给模板引擎。

## 4. /start 两条消息

真实 Bot `/start`（`handlers.rs`）：
1. 第一条：`start_page` 的欢迎正文（`MenuDoc.root_text` 模板覆盖，否则 `root` 默认模板）+ 内联菜单；
2. 第二条：`start_hint_text`（`MenuDoc.start_hint_text` 模板覆盖，否则 `start_hint` 默认 `👇 在输入框发送你想找的关键词`）+ `ReplyKeyboardMarkup` 与输入框占位符。

两条消息随 `MenuDoc` 按系统 BOT 保存/发布/回滚，克隆 BOT 跟随父系统 BOT；旧全局 setting `bot_menu_root_text` / `bot_menu_start_hint` 与 `/api/admin/menu-root` 已删除（迁移 `0062` / `0063`）。

## 5. 编排器交互契约（Token 编辑器）

- 统一组件 `createTokenEditor` / `createVarBar`（`admin/js/views/menu_editor/token_editor.js`）：`contenteditable` 编辑区 + `contenteditable=false` 变量胶囊；全站模板文本区只复用这一套。
  - 文字可自由输入/换行（Enter 输入 `\n`，粘贴纯文本并把已知 `{key}` 转成 token）；变量为原子 token，不可进入内部编辑，可整体选中/删除/移动；序列化时输出规范 `{key}`，与展示内容无关。
  - **显示规则**：
    - 配置变量：系统设置已配置 → 胶囊内显示**实际配置内容**（如 `{搜搜}`、`{SouSou}`）；未配置/为空 → 显示变量定义名（如 `{品牌}`）。
    - 动态变量：胶囊内**完整显示**该变量在当前页面的实时内容（保留换行与全部文本，不截断、不省略，胶囊可多行换行并随内容自适应高度）；未定义/无结果为空 → 显示变量定义名（如 `{热搜词列表}`）。
  - 底部变量栏：
    - 配置变量色块：有配置显示内容（`搜搜` / `SouSou` / `@sousou_cn` / `@sousou_vip_bot`），未配置显示 `{变量名}`；点击插入对应 token。
    - 动态变量：沿用上一版「＋ 动态变量」按钮弹出列表（每项显示定义名 `{时间窗}` `{热搜词列表}`… + 说明），点击后插入编辑器（显示完整实时内容）并收起。
  - 正文编辑器初始值与默认模板来自 schema `body_templates[templateKey]`（有覆盖用覆盖模板）；根欢迎语/输入框提示/内部页/模块页分别绑定 `root_text` / `start_hint_text` / `PageDoc.body_template`；异步拉取 `menu-preview?node_key=` 的 `body_vars` 实时回填动态 token；「恢复默认」清空覆盖并恢复内置模板。
  - 根菜单面板 = 第一条消息（根欢迎语，弹性高度）+ 第二条消息（输入框提示，紧凑编辑器）；两条消息各自支持配置变量插入、恢复默认、自动保存，手机实时预览同步更新。
  - 模块页面正文：节点绑定 `open_page` 且目标页在 `page_template_keys` 中时，在按钮设置下方显示同一 Token 编辑器；保存写入 `MenuDoc.pages[page_key].body_template`，运行时/预览统一应用。
  - Bot 资料页（点击手机头像进入）名称单行输入 + 简介/描述 Token 编辑器（仅配置变量，复用 `/api/admin/bot-profile`）；手机左下角按钮点击打开 BotMenuButton 文案快速编辑（复用 `/api/admin/brand`）。

## 5.1 Telegram HTML 与实时预览

- 模板中的 Telegram HTML 标签（`<b>/<i>/<code>/<a>` 等）必须保留：Telegram 依赖它们在 `ParseMode::Html` 下识别加粗/斜体/等宽/链接；去掉不会报错但会失去样式，不能作为默认清理动作。
- 手机预览使用 `renderTelegramHtml` 按白名单解析模板与动态正文，生成 `strong/em/code/a` 等 DOM，与 TG 客户端渲染一致（不再用 `botMenuPlainText` 抹成纯文本）；未知标签按普通文本保留，链接经 `safeUrl` 过滤。
- **编辑区同样识别 HTML 标签（不显示符号）**：`createTokenEditor` 的 `appendParsed` 将白名单标签解析为行内格式 DOM（`strong/em/u/s/code/pre/blockquote/a/br`），编辑器内直接看到加粗/等宽等效果；不显示 `<b>`/`</b>` 字面量。`serializeChildren` 输出规范 Telegram HTML（`<b>/<i>/<u>/<s>/<code>/<pre>/<blockquote>/<a href>/<br>`），普通文本节点自动转义 `& < >`，`{变量}` 仍输出为 `{key}`；未知标签按普通文字显示并转义。编辑往返保持样式与动态变量不丢失。
- 动态变量胶囊内展示时去除标签后完整展示（`botMenuPlainText`，保留换行、不截断），不影响模板本身与 Telegram 格式。

## 6. 测试

- `body_vars.rs` 单测：配置/动态 token 单遍解析、未知 token 运行时保留、作用域校验、模板与变量清单。
- `cargo test -p sousou-bot -p sousou-admin` 覆盖既有页面正文断言。
- CDP 验证：根两消息拆分与提示编辑/恢复、模块页正文覆盖应用与恢复、Token 胶囊显示实际内容、配置变量色块内容、动态弹层插入与恢复、Bot 资料与 BotMenuButton 快速编辑、1366×768 面板不溢出。
