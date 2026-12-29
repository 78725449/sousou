# 菜单 = 品牌（多品牌系统）· 契约冻结（2026-12-27）

> 状态：**契约冻结**。数据模型 / trait 签名 / 解析链 / HTTP API / 前端状态机一次定死，后续实现按此对齐。
> 依据：`07-menu-brand-design.md`（定稿版）+ 2026-12-27 确认的交互（五屏、选择器「未选择」、自动保存、唯一实现）。
> **2026-12-29 起方向被 `command-subject-contract.md` 取代**（「命令是主体」）：品牌字段 / `bot_menu_bindings` / 解析链 / 五屏交接保留；`menus.draft_doc` 与 `menu_revisions.doc` 的 MenuDoc 快照将被「白纸存储五张表」取代（`revision` 只快照覆盖/按钮/入口），页面概念整体删除。实施完成前本文仍描述现状。

> 唯一实现：不保留旧 `bot_menus`（bot_username 键）接口、不保留 `brand::current()` 全局快照、不保留 `latin` / `backup_bot` 字段。

## 1. 语义（定死）

- **一个菜单 = 一个品牌**。`menus.brand_name` 是菜单名、选择器显示名、`{品牌}` / `{brand}` 展开值（纯文本，trim 后非空，**不插变量**，不设长度上限，唯一）。
- 删除 `brand.latin` / `brand.backup_bot`。兼容：`Brand::expand` 里 `{英文}`/`{latin}` → `name`，`{备用}`/`{backup}` → 空串。
- 菜单字段：`brand_name` / `official_channel`（每品牌独立，earn 关注奖励读它）/ `menu_button`（Telegram `setChatMenuButton` 文案，默认 `{品牌}发现`）。
- 品牌解析链：**BOT → 绑定 → 菜单 → 品牌**。系统 BOT 用自己的绑定；克隆 BOT 继承父 BOT；未绑定回退**最早创建的菜单**（主菜单）；没有任何菜单则 `Brand::default()` + 空 `MenuDoc`。
- 主 BOT（env 第一个 BOT，`config.bot_endpoints.first()`）**不能解绑菜单**（后端 400）。克隆 BOT 不能绑定菜单（跟随父 BOT）。
- **不做**：品牌名插变量、`earning_rules` 拆品牌、`tx_id` 品牌后缀、`/api/brand` 按 initData、侧栏全局品牌切换器、菜单改名/删除接口、回滚品牌快照、旧 `brand_*` key 兼容读取。

## 2. 数据库（迁移 `0066_menu_brand.sql`）

```sql
CREATE TABLE IF NOT EXISTS menus (
    id BIGSERIAL PRIMARY KEY,
    brand_name TEXT NOT NULL UNIQUE,
    official_channel TEXT NOT NULL DEFAULT '',
    menu_button TEXT NOT NULL DEFAULT '',
    draft_doc JSONB NOT NULL DEFAULT '{}'::jsonb,
    published_revision_id BIGINT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_by BIGINT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE TABLE IF NOT EXISTS menu_revisions (
    id BIGSERIAL PRIMARY KEY,
    menu_id BIGINT NOT NULL REFERENCES menus(id) ON DELETE CASCADE,
    version_no INT NOT NULL,
    doc JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    published_at TIMESTAMPTZ,
    published_by BIGINT,
    note TEXT NOT NULL DEFAULT '',
    UNIQUE (menu_id, version_no)
);
CREATE TABLE IF NOT EXISTS bot_menu_bindings (
    bot_username TEXT PRIMARY KEY,
    menu_id BIGINT NOT NULL REFERENCES menus(id),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
```

迁移：每个 `bot_menus` 行 → 一条 `menus`（`brand_name` 取 `app_settings.brand_name` 或 `'搜搜'`；按 created_at 排序第一条用原名，其余加 ` · @{bot_username}`（key 归一后小写）保唯一；`official_channel` / `menu_button` 取 `brand_official_channel` / `brand_menu_button` setting，缺省空串）；`bot_menu_revisions` 复制进 `menu_revisions` 并**保留 `menus.published_revision_id` 指针**（旧表按 revision id 指 → 按 `(menu_id, version_no)` 重新定位到新行；不搬则已发布菜单迁移后变成未发布）；每条原 bot 写一行 `bot_menu_bindings`（`bot_username` trim / 去 `@` / 小写归一，与存储层同口径）。末尾 `DROP TABLE bot_menu_revisions; DROP TABLE bot_menus;`。

> 迁移的数据搬运分支由 PG-only 用例 `pg_contract_env::pg_0066_migrates_legacy_bot_menus_and_keeps_published_pointer` 守护（CI storage job 跑）：scratch 库重建 0061 旧表 + 数据 → 执行 0066 → 断言菜单/版本/绑定/published 指针/旧表清理。

## 3. Rust 类型（`sousou-core`）

`crates/sousou-core/src/brand.rs`：

```rust
pub const DEFAULT_MENU_BUTTON_TEMPLATE: &str = "{品牌}发现";
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Brand {
    pub name: String,
    #[serde(default)]
    pub official_channel: String,
    #[serde(default = "default_menu_button")]
    pub menu_button: String,
}
// Default: { name: "搜搜", official_channel: "@sousou_cn", menu_button: DEFAULT_MENU_BUTTON_TEMPLATE }
// expand(): {brand}|{品牌}|{latin}|{英文} -> name; {channel}|{频道} -> official_channel; {backup}|{备用} -> ""
// menu_button_text(): expand(menu_button).trim(); 空则 expand(DEFAULT_MENU_BUTTON_TEMPLATE)
// share_text() 保留
pub async fn primary_brand(storage: &dyn crate::traits::StorageRepository) -> Brand;
pub async fn brand_for_bot(storage: &dyn crate::traits::StorageRepository, bot_username: &str) -> Brand;
```

- `primary_brand` = `list_menus()` 第一条的 `brand()`，无菜单则 `Brand::default()`。
- `brand_for_bot(storage, username)` = binding(username) → menu.brand()；否则若该 username 是 DB 克隆 BOT 且 `parent_bot_username` 有绑定 → 父的 menu.brand()；仍无 → `primary_brand`。
- **删除**：`KEY_BRAND_*` 常量、`CURRENT` / `current()` / `publish()` / `load_from_storage` / 私有 `setting()`。

`crates/sousou-core/src/menu/store.rs`（替换 `BotMenu` / `BotMenuRevision`，导出 `Menu` / `MenuRevision`）：

```rust
pub struct Menu {
    pub id: i64,
    pub brand_name: String,
    pub official_channel: String,
    pub menu_button: String,
    pub draft_doc: Value,
    pub published_revision_id: Option<i64>,
    pub published_revision_no: Option<i32>,
    pub published_doc: Option<Value>,
    pub created_at: DateTime<Utc>,
    pub updated_by: Option<i64>,
    pub updated_at: DateTime<Utc>,
}
impl Menu { pub fn brand(&self) -> crate::brand::Brand; }

pub struct MenuRevision {
    pub id: i64,
    pub menu_id: i64,
    pub version_no: i32,
    pub doc: Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub published_at: Option<DateTime<Utc>>,
    pub published_by: Option<i64>,
    pub note: String,
}
```

`crates/sousou-core/src/traits/`（替换原 5 个 `*_bot_menu*` 方法）：

```rust
async fn list_menus(&self) -> Result<Vec<Menu>>;
async fn get_menu(&self, menu_id: i64) -> Result<Option<Menu>>;
async fn create_menu(&self, brand_name: &str, official_channel: &str, menu_button: &str, updated_by: Option<i64>) -> Result<Menu>;
async fn update_menu_brand(&self, menu_id: i64, brand_name: &str, official_channel: &str, menu_button: &str, updated_by: Option<i64>) -> Result<Menu>;
async fn save_menu_draft(&self, menu_id: i64, draft_doc: &serde_json::Value, updated_by: Option<i64>) -> Result<Menu>;
async fn publish_menu(&self, menu_id: i64, doc: &serde_json::Value, by: Option<i64>, note: &str) -> Result<MenuRevision>;
async fn list_menu_revisions(&self, menu_id: i64) -> Result<Vec<MenuRevision>>;
async fn rollback_menu(&self, menu_id: i64, version_no: i32, by: Option<i64>, note: &str) -> Result<MenuRevision>;
async fn get_bot_menu_binding(&self, bot_username: &str) -> Result<Option<i64>>;
async fn set_bot_menu_binding(&self, bot_username: &str, menu_id: Option<i64>) -> Result<bool>;
async fn list_bot_menu_bindings(&self) -> Result<Vec<(String, i64)>>;
```

语义：`list_menus` 按 id ASC；`list_menu_revisions` 按 version_no DESC；`save_menu_draft` / `update_menu_brand` / `publish_menu` 菜单不存在 → `SousouError::NotFound`；`rollback_menu` 找不到 revision → `NotFound`；`set_bot_menu_binding(username, None)` 删绑定、`Some(id)` upsert，返回写入是否成功；`bot_username` 统一 trim + 去 @ + 小写。

## 4. 运行时解析（唯一实现：`sousou_core::menu::resolve`）

> 2026-12-28 收口：解析链只保留**一份实现**（`crates/sousou-core/src/menu/resolve.rs`）。
> `brand_for_bot`、bot 运行时 `menu/resolver.rs`、后台 BOT 列表的菜单列全部走它；
> 之前 resolver 里多出来的「回退主 BOT 的绑定」步骤已删（契约 §1 是「未绑定回退最早创建的菜单」）。

- `BotRuntimeContext` 新增 `pub pinned_menu_id: Option<i64>`（预览/模拟渲染指定菜单；5 个构造点补 `pinned_menu_id: None`，preview 传 `Some(menu_id)`）。
- `MenuMode { Draft, Published }`、`EffectiveMenu { doc: MenuDoc, brand: Brand }`（只留消费者用到的字段：`owner_system_bot` / `menu_id` / `revision` / `is_fallback` 无人读，已删）。
- 解析链（`resolve_bot_menu`）：`pinned_menu_id` → `get_menu(id)`；否则 owner = 自己（系统 BOT）/ 父（克隆 BOT，仅当父是系统 BOT）/ 主 BOT，取 `get_bot_menu_binding(owner)` → `get_menu`；无绑定回退 `list_menus().first()`（主菜单）。`BotMenuResolution { owner_system_bot, bound, inherited_from, menu }`。
- `resolve_effective_menu(..)`：候选菜单按 `mode` 解析 doc（`Published` 只认 `published_doc`；`Draft` 认 `draft_doc`，无效回退 `published_doc`）；候选 doc 无效且候选不是主菜单 → 回退主菜单同 mode 的 doc；都没有 → 空 `MenuDoc`。**`brand` 始终取候选菜单的 `menu.brand()`**（绑定链），与 doc 是否回退无关。
- `resolve_brand(..)` = 候选菜单品牌（`resolve_effective_menu(..).brand` 与它同值，但不解析 doc）。
- `handlers/runtime.rs::live_ctx` 改 **async**：`pub(crate) async fn live_ctx(mut ctx: BotRuntimeContext) -> BotRuntimeContext { ctx.brand = crate::menu::resolve_brand(&ctx).await; ctx }`；11 个调用点改 `live_ctx(ctx).await`。
- `crates/sousou-bot/src/brand.rs`：删 `load(engine)`，只保留 `pub use sousou_core::brand::*;`（不要再写私有 `use ...::Brand`，会 E0603 遮蔽）。
- 13 处 `brand::load(engine)` → `sousou_core::brand::brand_for_bot(storage, username)` 或 pinned menu 的 brand：orchestrator 启动/子 BOT 监管/巡检、jobs（按 `job.bot_username`）、sub_bot（bind/guard）、preview（按 `menu.brand()`）。`brand_for_bot` 现为 `resolve_bot_menu_by_storage(.., &[])` 的薄封装。
- 后台 BOT 列表菜单列（§9.3）走 `BotMenuDirectory`（同一套纯规则，一次加载快照、逐行纯内存解析）。

## 5. 后台 HTTP API（`sousou-admin`）

**删除**：`/api/admin/bot-menu`、`/api/admin/bot-menu/{bot}/draft|publish|rollback|revisions`、`POST /api/admin/brand`。

| 路由 | 请求 | 响应 |
|---|---|---|
| `GET /api/admin/menus` | — | `{ menus: [{id, brand_name, official_channel, menu_button, has_menu, published_revision, updated_at}], brand: Brand }`（id ASC） |
| `POST /api/admin/menus` | `{brand_name, official_channel?, menu_button?}` | `{ok:true, menu: MenuRow}`；空名 → 400 `"品牌名不能为空"`；重名 → 400 `"品牌名已存在"` |
| `GET /api/admin/menus/{id}` | — | `{menu, has_menu, draft_doc, published_revision_id, published_revision, published_doc, revisions, schema, catalog, brand, menu_button_text, lint, bound_bots, affected_bots}` |
| `POST /api/admin/menus/{id}/brand` | `{brand_name, official_channel?, menu_button?}` | `{ok:true, menu, brand, menu_button_text}`；重名 → 400 |
| `POST /api/admin/menus/{id}/draft` | `{doc}` | `{ok:true, menu_id, draft_doc, updated_at, lint}` |
| `POST /api/admin/menus/{id}/publish` | `{doc?, note}` | `{ok:true, menu_id, revision, lint, bound_bots, affected_bots}` |
| `POST /api/admin/menus/{id}/rollback` | `{version_no, note}` | `{ok:true, menu_id, revision, draft_doc}` |
| `GET /api/admin/menus/{id}/revisions` | — | `{menu_id, revisions}` |
| `POST /api/admin/bot-instances/{username}/menu` | `{menu_id: i64 \| null}` | `{ok:true, username, menu_id, menu_name, menu_inherited_from}` |
| `GET /api/admin/bot-instances` | — | 每行加 `menu_id` / `menu_name` / `menu_inherited_from` |
| `GET /api/admin/menu-preview` | query 用 `menu_id`（去掉 `bot`） | 原样（`kind/page/toast/prompt/refresh/none`） |
| `POST /api/admin/bot-simulate` | body 加 `menu_id?` | 原样 |
| `GET /api/admin/brand` | — | `{brand: primary_brand}` |
| `GET /api/brand` / `/api/menu` / notify-templates | — | brand 一律 `primary_brand` |

- `bound_bots` = 直接绑定该菜单的系统 BOT 用户名列表；`affected_bots` = `bound_bots` + 克隆 BOT（`parent_bot_username` 指向它们）。
- 绑菜单端点：克隆 BOT → 400；主 BOT 且 `menu_id=null` → 400；菜单不存在 → 404。
- `admin_set_bot_profile`：逐 BOT 用 `brand_for_bot` 解析 brand 再 push；`admin_get_bot_profile` 用 `primary_brand`。
- `sub_bot_policy_json`：`{brand:{name}, name_keywords:[name], default_name, max_per_user, token_encryption_configured}`。

## 6. 前端（`sousou-admin/src/admin/js`）

状态：`editorState.phoneScreen ∈ 'desktop' | 'profile' | 'chat'`；`editorState.channelTab ∈ 'bot' | 'channel' | 'group'`（chat 屏按 channelTab 是 BOT 页 / 频道页 / 群组页）。新增 `editorState.menus = []`、`editorState.menuId = null`（编辑对象；`bot` 保留作显示 username）。

- 选择器默认项「未选择」：手机 `desktop`（壁纸 + 一个 Telegram 图标），左树/右面板空态提示。选中品牌 → `profile`；点 `+` → `profile`（空白新建表单：品牌名[必填]、官方频道、菜单按钮文案）。
- `profile`（主页/头像页）：头像首字、品牌名、简介/描述（`bot_profile` 模板按该品牌展开的只读预览）、`@username`、打开应用；保存：新建 → `POST /api/admin/menus` 后自动选中并切 `chat`；已有品牌 → `POST /api/admin/menus/{id}/brand`。`‹` 返回 → `chat`。
- `chat`（BOT 页）：现有 `renderPhone`；点头像/标题 → `profile`；无「返回主屏」按钮。左列 tab 频道/群组 → 改 `channelTab` 并切频道页/群组页。
- 顶栏 v3：`[品牌名 ▾] [+] · 已发布 vN ▾（历史浮层）/尚未发布 · 未发布更改 · [发布]`；删「历史版本」按钮与保存按钮（自动保存），`menu-autosave` 保留。切菜单前 `flushPendingSave()`。
- 发布弹窗：「将影响 N 个 BOT：@a @b」用 `affected_bots`。
- `bots.js` BOT 列表加「菜单（品牌）」列：系统 BOT 下拉（全部品牌 +「未绑定（继承主菜单）」），克隆 BOT 文本「继承 @parent · 品牌名」，未绑定「继承主菜单 · 品牌名」；改选调 `POST /api/admin/bot-instances/{username}/menu`。
- `system.js` 删品牌配置表单；通知模板提示改 `{品牌} {频道}`。`core.js` `brandState`、`feed.js` `BRAND` 去 `latin`/`backup_bot`。

## 7. 验收

- `cargo check --offline --workspace --tests` 0 error
- `cargo nextest run --offline --workspace` 全绿
- grep：`brand::current|brand::publish|get_bot_menu|save_bot_menu_draft|publish_bot_menu|list_bot_menu_revisions|rollback_bot_menu|\.latin\b|backup_bot` → 0 命中（`brand.rs` 兼容字面量 `{latin}` / `{backup}` 除外）
- 架构护栏 `architecture_layers.rs` 全绿

## 8. 文件归属（并行实现时互斥）

| 工作线 | 允许改的文件 |
|---|---|
| ① core 契约 | `crates/sousou-core/src/brand.rs`、`crates/sousou-core/src/menu/store.rs`、`crates/sousou-core/src/traits/`、`crates/sousou-core/src/body_vars.rs`、`crates/sousou-core/src/bot_profile.rs`、`crates/sousou-core/src/notify_templates.rs` |
| ② 存储 | `migrations/0066_menu_brand.sql`、`crates/sousou-storage/src/memory/`、`crates/sousou-storage/src/pg/`、`crates/sousou-storage/tests/storage_contract/bot_menu.rs` |
| ③ bot 运行时 | `crates/sousou-bot/src/{brand.rs,context.rs,lib.rs,menu.rs,jobs.rs,sub_bot.rs,profile.rs,commands.rs,view_support.rs}`、`crates/sousou-bot/src/menu/resolver.rs`、`crates/sousou-bot/src/handlers/{runtime.rs,orchestrator.rs,preview.rs,message.rs,inline.rs,membership.rs,tests.rs}`、`crates/sousou-bot/src/callbacks.rs`、`crates/sousou-bot/src/features/earn/actions.rs`、`crates/sousou-bot/src/features/test_support.rs`、`crates/sousou-bot/src/features/wallet/actions.rs` |
| ④ admin 后端 | `crates/sousou-admin/src/console/menu.rs`、`crates/sousou-admin/src/console/bots.rs`、`crates/sousou-admin/src/console/platform.rs`、`crates/sousou-admin/src/console/public_api.rs`、`crates/sousou-admin/src/console/users.rs`、`crates/sousou-admin/src/console/mod.rs`、`crates/sousou-server/tests/server_contract/admin_console.rs` |
| ⑤ 前端 | `crates/sousou-admin/src/admin/js/views/bot_menu.js`、`.../views/menu_editor/{state.js,phone.js,inspector.js,token_editor.js}`、`.../views/bots.js`、`.../views/system.js`、`crates/sousou-admin/src/admin/js/core.js`、`crates/sousou-admin/src/feed.js`、`crates/sousou-admin/src/admin/admin.css` |

## 9. 补充契约（实现对齐用）

### 9.1 bot `admin_api` 预览/模拟函数签名（2026-12-28：统一收进 `PreviewRequest`）

> 原先 5 个函数各带 8~13 个位置参数，靠 `#[allow(clippy::too_many_arguments)]` 掩盖
> （`docs/code-quality-standard.md` §5.3 T4 / §7 反模式）。现在公共参数收进 `PreviewRequest`，
> 5 个 `#[allow]` 全部删除；`PreviewRequest` 经 `admin_api` 导出（`admin_api` 符号 16 个）。

```rust
// crates/sousou-bot/src/handlers/preview.rs（re-export 路径不变）
pub struct PreviewRequest {
    pub engine: Arc<SearchEngine>,
    pub payment: Option<Arc<sousou_payments::PaymentService>>,
    pub username: String,            // 渲染身份（见 §9.3 的 BOT 选择）
    pub public_base_url: Option<String>,
    pub uid: i64,
    pub display_name: String,
    pub mode: String,                // "draft" | "published"
    pub menu_id: Option<i64>,        // pinned 菜单（= 品牌）
}

pub async fn preview_bot_menu_root(req: PreviewRequest) -> MenuRootPreview
pub async fn preview_bot_menu_page_outcome(req: PreviewRequest, page_key: Option<&str>, runtime_inputs: &BTreeMap<..>) -> MenuPreviewOutcome
pub async fn preview_action_outcome(req: PreviewRequest, action_id: &str, args: &str, page_id: Option<&str>, region_key: Option<&str>, extra_inputs: &BTreeMap<String, Value>) -> MenuPreviewOutcome
pub async fn simulate_bot_message(req: PreviewRequest, text: &str) -> Option<MenuPreviewPage>
pub async fn simulate_bot_search_callback(req: PreviewRequest, text: &str, callback: &str) -> Option<MenuPreviewPage>
```

- `preview_context(&req)` 构建 `BotRuntimeContext`（`pinned_menu_id = req.menu_id`，`preview = true`）；`preview_ctx(&req, mode)` **只解析一次** `resolve_effective_menu`，并把 `effective.brand` 写入 `ctx.brand`（不再为取品牌再解析一遍）。
- `preview_bot_menu_root` 里 `menu_button` 取 `ctx.brand.menu_button_text()`，`hint_text` 用 `ctx.brand` 展开，根页用 `menu::render_root_page(&ctx, &effective.doc, uid)` 渲染。
- admin 侧 `console::platform::simulate_username` + `preview_request` 是 `admin_preview_bot_menu` 与 `admin_bot_simulate` 的共用构造（渲染身份同一实现）。

### 9.2 后台 handler / 结构体命名（cross-file 对齐）

`crates/sousou-admin/src/console/menu.rs` 导出（`pub(super)`）：
`admin_list_menus`、`admin_create_menu`、`admin_get_menu`、`admin_update_menu_brand`、`admin_save_menu_draft`、`admin_publish_menu`、`admin_rollback_menu`、`admin_list_menu_revisions`、`admin_preview_bot_menu`。

`crates/sousou-admin/src/console/bots.rs` 新增（`pub(super)`）：
```rust
#[derive(Deserialize)]
pub(super) struct BotMenuBindReq { #[serde(default)] pub menu_id: Option<i64> }
pub(super) async fn admin_bind_bot_menu(State(st): State<AdminState>, Path(username): Path<String>, Json(req): Json<BotMenuBindReq>) -> ApiResult
```
`console/mod.rs` 路由：`use bots::{..., admin_bind_bot_menu};` + `.route("/api/admin/bot-instances/{username}/menu", post(admin_bind_bot_menu))`（放在 `/{username}/active` 附近）。

`console/mod.rs` 路由替换：删 `/api/admin/bot-menu`、`/api/admin/bot-menu/{bot}/…`、`POST /api/admin/brand`（`admin_set_brand` 从 platform.rs 删除）。
新增：
```
GET  /api/admin/menus                      -> admin_list_menus
POST /api/admin/menus                      -> admin_create_menu
GET  /api/admin/menus/{id}                 -> admin_get_menu
POST /api/admin/menus/{id}/brand           -> admin_update_menu_brand
POST /api/admin/menus/{id}/draft           -> admin_save_menu_draft
POST /api/admin/menus/{id}/publish         -> admin_publish_menu
POST /api/admin/menus/{id}/rollback        -> admin_rollback_menu
GET  /api/admin/menus/{id}/revisions       -> admin_list_menu_revisions
GET  /api/admin/menu-preview               -> admin_preview_bot_menu   (query: menu_id, mode, uid, name, page_id/key, action, args, region_key, inputs, runtime_inputs)
POST /api/admin/bot-simulate               -> admin_bot_simulate       (body 加 menu_id?: i64)
GET  /api/admin/brand                      -> admin_get_brand          (primary_brand)
```

### 9.3 BOT 列表菜单列解析

- 直接有绑定的系统 BOT：`menu_id = 绑定`、`menu_name = 菜单.brand_name`、`menu_inherited_from = null`。
- 系统 BOT 未绑定：取 `list_menus()` 第一条（无则全 null）；`menu_inherited_from = 主 BOT 用户名`（自己就是主 BOT 时 `null`）。
- 克隆 BOT：owner = `parent_bot_username`（有效系统 BOT）否则主 BOT；取 owner 的绑定（无绑定取第一条菜单）；`menu_inherited_from = owner`。
- 主 BOT = `st.config.bot_endpoints.first()` 的 username（小写去 @）。
- 删 BOT：`delete_bot_instance` 顺带删该 bot 的绑定行（memory + pg 都在存储层做）。
- 新增 BOT：不自动绑定（继承主菜单）。

### 9.4 存储重复名错误约定

- `create_menu` / `update_menu_brand` 撞唯一：存储返回 `SousouError::Storage("duplicate brand_name".into())`（PG 用 `ON CONFLICT DO NOTHING RETURNING` / 捕获唯一冲突；memory 查重）。
- 后台 handler 先 `list_menus()` 预检重名 → 400 `"品牌名已存在"`（空名 → 400 `"品牌名不能为空"`）。
- `create_menu` 的 `menu_button` 传空串存空串（显示时 `Brand::menu_button_text()` 会回退默认 `{品牌}发现`）；后台创建时 `official_channel` / `menu_button` 缺省为 `""`。

