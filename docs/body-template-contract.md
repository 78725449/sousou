# 页面正文 Token 契约（Stage 9 当前口径）

> **Stage 9 已实施（2026-12-27）**：动态变量形成有状态结果区，支持局部刷新与 `next_inputs` 分页；`VariableDef` 新增 `pagination`；动态变量来源唯一为 `catalog.variables`，配置变量唯一为 `schema.body_vars.config`（`brand_field` / `css_class`）。详见 `result-region-contract.md`。

> **2026-12-29 起方向被 `command-subject-contract.md` 取代**（「命令是主体」）：token 渲染机制（`body_template` / 正文变量 / `pagination` / 局部刷新）保留；但 `PageDoc.body_template`、`MenuDoc.start_hint_text` 所属的页面模型将删除（屏幕由 flow 的 Show 步骤现场生成）。实施完成前本文仍描述现状。

> 唯一实现：`sousou-bot/src/body_vars.rs`；后台编排 token 编辑器复用同一契约。

- 页面正文保存为 `PageDoc.body_template` 字符串；`/start` 提示文案保存为 `MenuDoc.start_hint_text`。
- 系统配置变量固定为 `{品牌}`、`{英文}`、`{频道}`、`{备用}`（解析兼容英文别名并归一）。
- 动态变量来自 `features::catalog` 的 `variables` 声明（当前 19 个），是后台 `catalog.variables` 的唯一来源；不是旧模块 manifest、`root_text`、`templates` 映射或页面默认模板。
- 页面插入正文变量会同步写入 `inserted_variables`；仅作为按钮数据源可单独加入 `inserted_variables` 而不进正文。
- 保存/发布前校验：未知 token 拒绝；页面变量按钮必须引用本页已插入变量；模板引用的字段/输入必须存在于生产者动作 schema。
