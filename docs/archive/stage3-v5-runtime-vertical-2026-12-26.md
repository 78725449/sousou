# 阶段 3 · v5 MenuDoc 渲染内核与 discover 纵线（2026-12-26）

> 状态：后端纵线已完成。前端与持久化的 v5 切换仍属阶段 4/5。

## 1. v5 渲染内核

新增 `crates/sousou-bot/src/menu/v5_runtime.rs`，只消费：

- 冻结 `OrchestrationCatalog`（动作/变量声明）
- `MenuDoc`（独立页面、独立按钮、绑定）
- 唯一 `ActionRegistry`

渲染能力：

- Page 按钮：生成稳定短回调 `v5p:<fnv1a>`，支持通过 `resolve_page_callback` 反查页面；
- Action 按钮：生成 `a:<action_id>` 回调；
- Url 按钮：校验并生成 URL 按钮；
- Variable 按钮：
  - 执行变量 `producer_action` 读取 `ActionOutcome::Data`；
  - 按模板 `layout`（columns/max_items/max_rows）生成按钮网格；
  - 使用 `label_field` 作为按钮文案；
  - `VariableTemplateTarget::Action` 自动把当前项字段编码为 `a:<action_id>:<field>=<value>`；
  - `Url` / `Page` 模板目标同样支持；
  - 空数据的静态模板（如随机按钮）可生成单按钮。

## 2. 回调参数解码

`handlers/action_runtime.rs` 的 `resolve_action_alias` 增加 schema 驱动 `key=value` 解码：

- 例：`a:discover.category_keywords.open:category_id=0`
- 按 `ActionDef.input.fields` 的类型解析 Number/Bool/Text；
- 不允许未知字段或类型解析失败时注入非法值。

## 3. Discover 纵线验收

测试 `menu::v5_runtime::tests::discover_vertical_renders_variable_and_executes_category_action_in_preview` 覆盖：

1. 构造 v5 `MenuDoc`：开始页 → 发现页（插入变量 `分类`，变量按钮 `category_list`）；
2. `MenuDoc::validate` 通过；
3. 渲染开始页，Page 按钮回调可反解到发现页；
4. 渲染发现页，执行 `discover.categories.query` 数据动作并生成 3 列分类按钮网格；
5. 读取首个按钮 `a:discover.category_keywords.open:category_id=...`；
6. 经通用回调解码得到 `ActionInput`；
7. 在 `preview=true` 环境执行动作，返回 `PageView`，无真实写入；
8. 全链路不查询 legacy `capabilities::menu_data` / `button_registry`。

## 4. 验证

```text
cargo test --offline -p sousou-core --quiet     116 lib + 6 integration passed
cargo test --offline -p sousou-bot --lib --quiet 115 passed
cargo check --offline --workspace --quiet       passed
```

## 5. 下一步

- 阶段 4：把前端菜单编排与 Bot 渲染接到 v5 `MenuDoc + catalog + ActionRegistry`；
- 阶段 5：清理旧 `capabilities` / `menu_data` / `menu/modules` / `button_registry` / `ActionVerb` / `ButtonSource`，迁移持久化 `MenuDoc` 与历史 menu 快照；
- 在持久化迁移前，保留旧 v4 运行时以不破坏当前已发布菜单。
