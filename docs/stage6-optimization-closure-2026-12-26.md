# 阶段 6 · 优化收口与治理门禁（2026-12-26）

> 状态：已完成。来源为阶段 0–5 收口后的自检清单；本轮把契约缺口、体验回归和工程门禁一次补齐。

## 1. 动态变量数据源管理（P0）

- 页面区新增「页面数据源」胶囊：列出 `PageDoc.inserted_variables`，可逐项查看与移除。
- `＋ 动态变量` 仍是「插入正文 token」，插入即加入页面数据源。
- 新增 `＋ 数据源`：只把变量加入 `inserted_variables` 作为按钮数据源，不修改正文；手机右键 `内联变量` 立即可见该变量声明的模板。
- 移除保护：
  - 正文仍含 `{变量}` token → 阻止并提示先从正文移除；
  - 仍有 `ButtonBinding::Variable` 引用该变量 → 阻止并提示先删除/更换变量按钮。

## 2. 统一 dry-run 预览协议（P0）

`GET /api/admin/menu-preview` 的 `action` 与 `page_id` 分支统一返回标准 tagged 结果：

```json
{ "kind": "page", "page": { }, "toast": "可选" }
{ "kind": "toast", "text": "..." }
{ "kind": "prompt", "text": "...", "cancel_label": "可选" }
{ "kind": "refresh", "text": "可选" }
{ "kind": "none", "reason": "draft_invalid|page_not_found|action_not_found|ack|..." }
```

- Action 分支按 `ActionOutcome` 全量映射：`Page` / `ToastThenPage` / `Toast` / `Text` / `EditText` / `EditPromptText` / `Url` / `Data` / `Prompt` / `Refresh` / `Ack`。
- 页面分支对未完成草稿或缺失页面返回 HTTP 200 `{kind:"none"}`，不再产生控制台 404；`MenuDoc::validate` 未通过时不执行渲染。
- 前端 `previewAction` 按五种结果分别反馈（页面、提示、输入提示、刷新、无结果），HTML 片段在 toast 中还原为纯文本；草稿已知 `lint.ok=false` 时不发预览请求，直接用本地文档渲染。
- 新增单测 `preview_contract_tests::dry_run_outcomes_serialize_to_standard_tagged_kinds`。

## 3. Producer 缓存与只读保护（P1）

- `menu/v5_runtime.rs` 单次 `render_page` 内建立 `producer_cache`：页面正文变量与变量按钮共享同一 producer 结果（按 `producer_action` 记忆化），避免重复执行/重复查库。
- 仅 `ActionEffect::Read` 的 producer 允许被页面渲染调用；Write/Payment/External 或未注册 producer 直接跳过，保证预览与运行渲染零副作用。

## 4. 交互体验优化（P1）

- 页面选择器（130 项）与动作选择器（52 项）增加可搜索筛选框，按名称/id 过滤；当前已选项始终保留，避免筛选丢失选择。
- 手机输入区恢复关键词搜索预览：输入关键词 → 调用 `/api/admin/bot-simulate` → 手机内显示模拟搜索结果卡与按钮行；切换页面/按钮/命令/渠道自动清除搜索预览。
- 保留原有 9:16 手机、三段右侧面板、左树单支展开与三处拖动/选中同步。

## 5. 长期治理门禁（阶段 6）

- 新增永久 v5 快照 fixture：`crates/sousou-core/tests/fixtures/stage5/manual-menu-v5.json`。
- 新增集成测试 `crates/sousou-core/tests/stage5_governance.rs`：
  - `migrated_v5_manual_menu_snapshot_validates_against_frozen_catalog`：130 页 / 385 按钮 / 52 动作 / 13 入口 / 13 变量，`MenuDoc::validate(catalog)` 零违约；
  - `retired_menu_and_action_shell_symbols_are_absent`：扫描全部 crate 源码，断言旧架构符号（`button_registry` / `ActionVerb` / `ButtonSource` / `PromptSpec` / `InputKind` / `CapabilityManifest` / `menu::registry` 等）零命中。
- 新增可复用迁移/导入脚本：
  - `scripts/menu/migrate_v4_to_v5.py`（v4 快照 → v5，含矩阵映射、变量归并、未知正文 token 静态化统计）；
  - `scripts/menu/import_v5_snapshot.py`（通过后台 draft → publish API 幂等导入，校验 lint 零错误）。

## 6. 验证

- `cargo test --offline --workspace --quiet`：**64 个测试套件全部通过，0 failed**（日志 `scripts/runtime/2026-12-26-stage4/cargo-test-workspace-final.log`）。
- `cargo check --offline --workspace`：通过。
- `cargo build --offline -p sousou-server --bin sousou`：通过。
- JS `node --check`：全部修改模块通过。
- Playwright（`qa-stage4-optimizations.cjs`）：数据源仅添加不改正文、变量按钮右键可见、移除引用保护、选择器筛选 131→3、关键词搜索模拟卡与按钮正常；**consoleErrors=0，httpErrors=0**。
- 预览协议 API 实测：`page / none(page_not_found) / prompt / toast / none(ack) / none(action_not_found)` 全部 HTTP 200 标准 tag。
