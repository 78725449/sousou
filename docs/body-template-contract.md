# 页面正文 Token 模板契约（Body Vars / Token Template）

> 2026-12-18 锁定。唯一实现：`crates/sousou-bot/src/body_vars.rs`；后台编排复用同一契约。

## 1. 模型

页面正文 = **可编辑文案** + **不可编辑变量 token**（不是固定 Body Blocks，也不是整段自由文本覆盖）：

- **配置变量**（`BodyVarKind::Config`，全局可用，来自系统设置 → 品牌配置）：
  `{品牌}`（brand.name）`{英文}`（brand.latin）`{频道}`（brand.official_channel）`{备用}`（brand.backup_bot）。
- **动态变量**（`BodyVarKind::Dynamic`，由页面渲染器按当前实时数据填充）：如 `{时间窗}` `{热搜词列表}` `{榜单条目}` `{用户昵称}` `{营销余额}` 等，每个变量在 `DYNAMIC_VARS` 中登记 `key / label / description / templates`，只在所属模板页面出现。
- 模板以规范 `{key}` 字符串保存（`menu_items.body_text`、`bot_menu_root_text`、`bot_menu_start_hint`）；英文别名 `{brand}/{latin}/{channel}/{backup}` 在解析时归一为中文变量。
- 一次扫描渲染：`resolve_template(template, brand, vars)` 先查配置变量再查动态变量；未知 `{...}` 原样保留（但保存校验会拒绝未知变量）。
- 作用域校验：`validate_template(template, template_key)` — 配置变量全局合法，动态变量必须属于该模板 key；后台 `POST /api/admin/menu-items`、`POST /api/admin/menu-root` 保存前调用，非法返回 400。

## 2. PageView 与唯一渲染

`PageView` 增加：

```rust
pub struct BodyTemplateMeta {
    pub key: &'static str,                          // root / start_hint / submenu / hot_keywords / 各 builtin page key
    pub default_template: String,                   // 内置默认模板
    pub template: String,                           // 本次实际使用模板（节点覆盖优先）
    pub vars: BTreeMap<&'static str, String>,        // 本次动态变量值（HTML 安全）
}
pub body_template: Option<BodyTemplateMeta>
```

- 页面渲染器构造 `vars` 并调用 `pages.rs::tpl_view(ctx, key, vars, rows)`；模板与变量由 `body_vars::default_template(key)` 统一提供。
- `menu.rs::render_menu_node`：
  - `builtin / hot_keywords / category_list / ranking_index / ranking_board / page / action`：节点 `body_text` 非空时只替换 `meta.template`，再用同一 `meta.vars` 重新 `resolve_template`，**不覆盖动态数据**。
  - `submenu`：默认模板 `<b>{按钮名}</b>`，动态变量 `{按钮名}`；节点 `body_text` 作为完整文案模板覆盖。
- `preview_menu_root`：返回 `{ text, rows, menu_button, hint_text, body_template, body_template_default, body_template_key: "root", body_vars }`。
- `preview_menu_node / preview_capability / simulate_bot_message`：返回 `body_template / body_template_default / body_template_key / body_vars`（`body_vars` 含配置变量与当前页面动态变量及其实时值）。
- `admin_orchestration_schema` 下发：`body_vars: { config, dynamic }`（dynamic 含 `templates` 作用域）、`body_templates: { key: 默认模板 }`。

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

业务逻辑（数据查询、按钮/markup 生成）仍保留在 `pages.rs` 各 `render_*` 函数，只把正文交给模板引擎。

## 4. /start 两条消息

真实 Bot `/start`（`handlers.rs`）：
1. 第一条：`start_page` 的欢迎正文（`bot_menu_root_text` 模板覆盖，否则 `root` 默认模板）+ 内联菜单；
2. 第二条：`start_hint_text`（`bot_menu_start_hint` 模板覆盖，否则 `start_hint` 默认 `👇 在输入框发送你想找的关键词`）+ `ReplyKeyboardMarkup` 与输入框占位符。

`/api/admin/menu-root`：`GET → { text, hint }`（仅返回已保存的自定义模板，空串代表用内置默认）；`POST { text?, hint? }` 分别校验并写入 `bot_menu_root_text` / `bot_menu_start_hint`。

## 5. 编排器交互契约（Token 编辑器）

- 统一组件 `makeTokenEditor`（`admin.js`）：`contenteditable` 编辑区 + `contenteditable=false` 变量胶囊。
  - 文字可自由输入/换行（Enter 输入 `\n`，粘贴纯文本并把已知 `{key}` 转成 token）；变量为原子 token，不可进入内部编辑，可整体选中/删除/移动；序列化时输出规范 `{key}`，与展示内容无关。
  - **显示规则**：
    - 配置变量：系统设置已配置 → 胶囊内显示**实际配置内容**（如 `{搜搜}`、`{SouSou}`）；未配置/为空 → 显示变量定义名（如 `{品牌}`）。
    - 动态变量：胶囊内**完整显示**该变量在当前页面的实时内容（保留换行与全部文本，不截断、不省略，胶囊可多行换行并随内容自适应高度）；未定义/无结果为空 → 显示变量定义名（如 `{热搜词列表}`）。
  - 底部变量栏：
    - 配置变量色块：有配置显示内容（`搜搜` / `SouSou` / `@sousou_cn` / `@sousou_vip_bot`），未配置显示 `{变量名}`；点击插入对应 token。
    - 动态变量：沿用上一版「＋ 动态变量」按钮弹出列表（每项显示定义名 `{时间窗}` `{热搜词列表}`… + 说明），点击后插入编辑器（显示完整实时内容）并收起。
  - 节点正文编辑器初始值与默认模板来自 schema `body_templates[templateKey]`（有覆盖用覆盖模板）；异步拉取 `menu-preview?node_id=` 的 `body_vars` 刷新动态 token 的显示内容；「恢复内置」清空覆盖并恢复默认模板。
  - 根菜单面板 = 第一条消息（根欢迎语，弹性高度）+ 第二条消息（输入框提示，紧凑编辑器）+ 快速定位；**不显示重复的展开预览面板**。两条消息各自支持配置变量插入、恢复默认、自动保存。
  - Bot 资料页简介/描述、根欢迎语/提示均复用同一 Token 编辑器与变量栏（仅配置变量）。

## 5.1 Telegram HTML 与实时预览

- 模板中的 Telegram HTML 标签（`<b>/<i>/<code>/<a>` 等）必须保留：Telegram 依赖它们在 `ParseMode::Html` 下识别加粗/斜体/等宽/链接；去掉不会报错但会失去样式，不能作为默认清理动作。
- 手机预览使用 `renderTelegramHtml` 按白名单解析模板与动态正文，生成 `strong/em/code/a` 等 DOM，与 TG 客户端渲染一致（不再用 `botMenuPlainText` 抹成纯文本）；未知标签按普通文本保留，链接经 `safeUrl` 过滤。
- **编辑区同样识别 HTML 标签（不显示符号）**：`makeTokenEditor` 的 `appendParsed` 将白名单标签解析为行内格式 DOM（`strong/em/u/s/code/pre/blockquote/a/br`），编辑器内直接看到加粗/等宽等效果；不显示 `<b>`/`</b>` 字面量。`serializeChildren` 输出规范 Telegram HTML（`<b>/<i>/<u>/<s>/<code>/<pre>/<blockquote>/<a href>/<br>`），普通文本节点自动转义 `& < >`，`{变量}` 仍输出为 `{key}`；未知标签按普通文字显示并转义。编辑往返保持样式与动态变量不丢失。
- 动态变量胶囊内展示时去除标签后完整展示（`botMenuPlainText`，保留换行、不截断），不影响模板本身与 Telegram 格式。

## 6. 测试

- `body_vars.rs` 单测：配置/动态 token 单遍解析、未知 token 运行时保留、作用域校验、模板与变量清单。
- `cargo test -p sousou-bot -p sousou-admin` 覆盖既有页面正文断言。
- CDP 验证：根两消息拆分与提示编辑/恢复、Token 胶囊显示实际内容、配置变量色块内容、动态 `<select>` 插入与恢复、1366×768 面板不溢出。
