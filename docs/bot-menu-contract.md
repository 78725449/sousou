# Bot 菜单编排契约（Stage 9 当前口径）

> **Stage 9 已实施（2026-12-27）**：结果区局部刷新、`mi:` 交互令牌、动作绑定方式、变量分页、命令注册化、后台单一变量源与稳定预览映射以 `result-region-contract.md` 为准。本文正文保留 Stage 8 设计背景；凡与当前契约冲突的旧口径（`r:` 刷新、`a:` 直拼长载荷、41 动作 / 13 入口计数、旧导航语义）均以 `result-region-contract.md` 为准。

> **2026-12-29 起方向被 `command-subject-contract.md` 取代**（「命令是主体」）：`ButtonBinding::Page` / `MenuDoc` 页面树 / `EntryTarget::Page` / `kind = menu` 三处按新契约要删；实施完成前本文仍描述现状。

> **2026-12-27 起「菜单 = 品牌」**：菜单实体迁到 `menus` / `menu_revisions` / `bot_menu_bindings`（迁移 `0066_menu_brand.sql`），后台 API 改为 `/api/admin/menus[/{id}]` 系列；品牌字段（`brand_name` / `official_channel` / `menu_button`）属于菜单。详见 `menu-brand-contract.md`，与本文冲突处以后者为准。

> 唯一事实源：`MenuDoc schema_version=5`（`menus.draft_doc` / `menu_revisions.doc`）+ `OrchestrationCatalog`（53 actions / 26 entrypoints / 19 variables）。
> 人工同构基线：`scripts/runtime/2026-12-26-stage4/manual-menu-v5.json` 与 `crates/sousou-core/tests/fixtures/stage5/manual-menu-v5.json`（138 pages / 387 buttons，lint 0）。

## 1. 三层边界

```text
命令注册表     只做入口与路由（commands.rs）
菜单编排 MenuDoc  只做页面、正文、按钮、页面目标与变量装配
动作注册表    只做原子读/写/支付/外部能力（ActionRegistry + features/）
```

- 命令、动作、菜单各有唯一注册点；运行时不保留第二套别名或兼容分发。
- `MenuDoc` 绑定只有 `Page / Action / Url / Variable / Unbound`；页面与按钮 ID 独立；禁止自指，允许共享页面、互指与跨命令引用。
- 页面导航、返回、首页、页面入口都是 `ButtonBinding::Page`；不存在 `nav.start`、`nav_back` 或导航动作。
- 动作只声明原子能力；静态菜单页由 `MenuDoc` 渲染。动作自身的动态结果页（搜索、广告确认、群设置面板等）是交互结果，不承载静态菜单树；不再生成旧导航按钮或旧别名回调。

## 2. 变量与动作

- `VariableDef`：`producer_action` + `producer_inputs`（字面量，按动作 schema 校验）+ `fields` + `templates`。
- 参数化查询动作不拆固定包装动作：热搜只有 `hot.keywords.query(window)`，榜单只有 `ranking.entries.query(board, sub, sort, minor, page)`；时间窗/榜单视图是不同 `MenuDoc` 页面，页面变量通过 `producer_inputs` 固定查询参数。
- 变量模板的 `input_bindings` 用当前项字段绑定动作输入；按钮右侧不再出现第二层动作参数。
- 动作回调只认 `a:<action_id>[:key=value...]`，按输入 schema 解析；未知动作/字段直接提示失效，不再静默 Ack。

## 3. 回调协议

- `v5p:<fnv1a>`：MenuDoc 页面切换
- `r:<fnv1a>`：MenuDoc 当前页刷新
- `a:<action_id>[:key=value...]`：已注册动作
- `s:<qid>:<cat>:<vsub>:<sort>:<cursor>:<kind>:<minor>`：搜索会话分页
- `t:<token>`：流量/入群验证令牌
- 旧 `m:`、`g:`、`s|`、`ads.center`、`ads.keyword`、`me.recharge`、`nav.start` 别名均已清零。

## 4. 页面数据与运行

- `runtime` 只读 `MenuDoc + catalog + ActionRegistry`；变量 producer 结果在一次渲染内按动作+输入缓存；只允许 `Read` 动作作为 producer。
- 后台菜单 API：`GET /api/admin/menus`（列表）与 `GET /api/admin/menus/{id}` 返回 draft/published/revisions + `catalog` + `schema.body_vars` + lint；`POST /api/admin/menus/{id}/draft|publish|rollback`；预览走 `/api/admin/menu-preview?menu_id=…` 的 `page/toast/prompt/refresh/none`；不存在重复的 orchestration-catalog 接口。
- 应用代码无默认菜单、无默认页面、无默认正文模板、无代码生成菜单；当前菜单仅来自持久化文档或显式导入发布。
