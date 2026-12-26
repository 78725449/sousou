# 阶段 5 · 旧壳清理、持久化迁移与最终审计（2026-12-26）

## 1. 旧壳清理结果

已删除（不再存在或被引用）：
- Bot：`menu/{button_registry,dependency_render,doc_render,registry,router,surface_bot,modules/*}.rs`、`legacy_actions.rs`、`capabilities/{catalog,dispatch,help,system,clone,growth,me,earn,assets,menu_data}.rs`。
- Core：`menu/{action,capability,doc,lint,plan}.rs`；`menu/mod.rs` 只保留 `contract / store / rule / style`。
- 旧符号基线（`sousou-bot/src`、`sousou-core/src`、`sousou-admin/src`，排除 docs/target）全部归零：
  `button_registry 0 | ButtonSource 0 | ActionVerb 0 | PromptSpec 0 | InputKind 0 | PromptInput 0 | CapabilityModule 0 | CapabilityManifest 0 | menu_data:: 0 | dispatch::dispatch_action 0 | internalPageKey 0 | node.source 0 | inferSourceFromAction 0 | actionForRegistryItem 0 | registryItemsByCategory 0 | menu::modules 0 | menu::registry 0 | ActionRequest 0 | legacy_actions 0`。
- `InputKind` 枚举移除；克隆 Token 待续输入改用无类型 `PendingInput { chat_id, prompt_id, created_at }`。
- `capabilities/` 目录仅保留动作 handler 共用的展示/查询辅助（ads/discover/group/hot/interpush/ranking/search），不再承载 manifest、命令或菜单声明。

## 2. 持久化 v4 → v5 迁移

- 源：`scripts/runtime/2026-12-25-menu-v4/manual-menu-snapshot.json`（旧版人工同构 130 页 / 385 节点 / 236 动作）。
- 转换器：`scripts/menu/migrate_v4_to_v5.py`，按 stage0 `migration-matrix.json` 与 `orchestration-catalog.json` 机械映射。
- 产物：`scripts/runtime/2026-12-26-stage4/manual-menu-v5.json`：
  - `schema_version=5`，130 页、385 按钮、13 个已声明动态变量；
  - 15 个旧分类广告位变量按钮统一归并到已声明变量 `广告位 / ad_slot_list`，并补入所在页 `inserted_variables`；
  - 211 处旧「仅正文页面变量」token 在冻结目录中没有对应 `VariableDef`，迁移时转为静态文本标签（保留可读语义，避免未知 token；不伪造未声明变量）。
- 落库路径：v5 JSON 直接通过 `POST /api/admin/bot-menu/{bot}/draft` + `publish` 写入 `bot_menus.draft_doc/published_doc` 与 `bot_menu_revisions.doc`；代码中没有任何默认菜单、默认页面或代码生成模板。
- 开发环境（无 `DATABASE_URL`）使用 `MemoryStorage`，重启后需用 `scripts/runtime/2026-12-26-stage4/import_v5_snapshot.py` 重新导入；接生产 PostgreSQL 时对同一 v5 JSON 执行一次 draft/publish 即落库，无需改代码。

## 3. 最终验证

- `cargo test --offline --workspace --quiet`：63 个测试套件全部 `ok`，0 failed（日志 `scripts/runtime/2026-12-26-stage4/cargo-test-workspace.log`）。
- `cargo build --offline -p sousou-server --bin sousou`：通过。
- `node --check`：修改的 JS 模块全部通过。
- v5 快照导库：`draft 200 lint ok errors 0`，`publish 200`。
- Playwright：初始态 + 交互流 + 嵌套树三套 QA 通过（手机 9:16、无页面溢出、页面异常 0）。
- 旧架构符号门禁：全部归零（见上）。

## 4. 已知边界

- 旧 44 个仅正文页面变量未进入 stage0 冻结的 13 个 `VariableDef`；当前迁移按静态标签保留，不提供动态值。若后续恢复对应动作变量，可新增 `features/<domain>` 变量声明并在 v5 页面正文重新插入原始 token。
- 本机无生产 `DATABASE_URL`，因此未对真实 PostgreSQL 执行迁移；提供的是可重复执行的脚本与已通过后台 API 验证的 v5 快照。


## 5. 阶段 6 治理补充（2026-12-26）

- 迁移产物固化到 `crates/sousou-core/tests/fixtures/stage5/manual-menu-v5.json`，由 `stage5_governance.rs` 持续验证 130/385/52/13/13 与零违约。
- 旧符号归零从一次性审计升级为源码扫描测试 `retired_menu_and_action_shell_symbols_are_absent`。
- 可复用导入脚本落在 `scripts/menu/import_v5_snapshot.py`。
- 最终全量测试：64 个套件通过、0 failed（`scripts/runtime/2026-12-26-stage4/cargo-test-workspace-final.log`）。
