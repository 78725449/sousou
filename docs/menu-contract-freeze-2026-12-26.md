# 菜单三线 + 前端方案 · 阶段 0 契约冻结与可行性验收（2026-12-26）

> 状态：**阶段 0 已完成**（契约类型、交叉校验、fixtures、旧到新迁移矩阵、验收测试均落地）；业务 handler、旧代码删除、前端改造与 DB 迁移尚未开始。
> 关系：本文件记录阶段 0 冻结产物与验收结论；架构依据为 `docs/capability-plugin-plan-2026-12-25.md` §13.1 / §13.5 / §13.6。

## 1. 阶段 0 结论

阶段 0 已冻结以下四份可编译/可校验契约，并用真实旧人工同构菜单数据验证了迁移覆盖：

1. 动作注册表契约：`sousou-core/src/action/` + `ids.rs`
2. 命令入口契约：`sousou-core/src/action/entrypoint.rs`
3. 动态变量/模板契约：`sousou-core/src/action/variable.rs`
4. 新菜单文档契约：`sousou-core/src/menu/contract.rs`

**可行性结论：没有发现阻塞后续开发的契约缺口。** 现有 130 页 / 385 节点 / 236 动作 / 43 命令 / 19 个变量模板组合 / 61 个页面变量全部有明确新契约去向（0 unmapped），并且所有绑定形态（页面/动作/变量/链接）与审批的页面引用规则（多引用、互指、跨命令显式目标、禁自指）都能被新契约表达和校验。

### 1.1 完成验收时的复核补强

首次自检发现 3 个会影响后续通用渲染/插件校验的缺口，已在阶段 0 内补齐并重新生成 fixtures，不留给后续阶段带病实现：

1. **条目文案不可推导**：多条目 `VariableTemplate` 新增 `label_field`，明确从变量哪个字段取按钮文案（如分类取 `title`、关键词取 `keyword`、充值金额取 `label`）；单条目可省略并回退模板标题。
2. **声明约束不闭环**：`OrchestrationCatalog::validate` 现在校验变量字段类型必须与生产者输出字段类型一致，变量模板的 `ItemField/PageContext/Literal` 绑定的输入必须允许对应 `InputSource`；动作输入 `allowed_sources` 也拒绝重复项。
3. **变量按钮归属不闭环**：`MenuDoc::validate` 现在要求 `ButtonBinding::Variable` 所用变量已加入所属页面的 `inserted_variables`，防止按钮引用当前页未声明的数据源。
4. **广告原子动作缺口（阶段 2 迁移前补齐）**：将 7 个广告动作补进冻结 catalog：`ads.order.view`、`ads.order.pay`、`ads.order.edit_creative`、`ads.order.recharge`、`ads.keyword.quote`、`ads.keyword.buy`、`ads.keyword.reminder.set`；`ads.order.create` 补齐下单输入字段（keyword/match_mode/target_chat/content/confirm/cancel）并声明 Page 输出；`ads.order.edit_creative` 补齐 confirm/cancel。fixtures/迁移矩阵已重新生成（52 动作，矩阵统计仍为 130/385/236/43，`unmapped=0`）。阶段 2 又为 `submit.create` 补齐可选 `target`，为 `report.create` 补齐 `target/reason` 输入字段。

结论：这些是阶段 0 契约缺口，已修复；不改变已定盘的交互与三线方向。

## 2. 冻结的代码产物

| 文件 | 冻结内容 |
|---|---|
| `crates/sousou-core/src/ids.rs` | `ActionId` / `PageId` / `ButtonId` newtype；透明 JSON 字符串；ID 格式规则；`p:<button_key>` 旧派生页 id 被 `is_valid_page_id` 拒绝 |
| `crates/sousou-core/src/action/mod.rs` | `ActionDef`、`ActionEffect`、`ActionInputField/Schema`、`InputSource`、`ValueKind`、`SelectOption`、`ActionOutputContract`、`ContractViolation`、`PendingActionSession`；`input_flow` 不进入契约 |
| `crates/sousou-core/src/action/entrypoint.rs` | `EntrypointSpec`、`EntryScope(bot/channel/group)`、`CommandKind(menu/flow/utility)`、`EntryTarget(Page/Action)`；命令唯一性与目标校验 |
| `crates/sousou-core/src/action/variable.rs` | `VariableDef`、`VariableField`、`VariableTemplate`（含多条目必填的 `label_field`）、`VariableTemplateLayout`、`VariableTemplateTarget(Action/Url/Page)`、`VariableInputBinding(ItemField/PageContext/Literal)` |
| `crates/sousou-core/src/action/catalog.rs` | `OrchestrationCatalog` 投影与交叉校验：action id 唯一、entrypoint target 可解析、variable producer/field/template 引用可解析、变量字段类型匹配 producer 输出、template input 与 `allowed_sources`/binding 合法 |
| `crates/sousou-core/src/menu/contract.rs` | 新 `MenuDoc`（`schema_version=5`）：独立 `PageDoc`/`ButtonDoc`、`ButtonBinding(Unbound/Page/Action/Url/Variable)`、页面引用校验（多引用/互指/跨命令允许，自指拒绝；变量按钮必须属于已插入该变量的页面）、未知旧字段 `deny_unknown_fields` |

关键冻结口径（与 §13.6 一致）：

- 动作按钮只绑定 `action_id`，**没有第二层动作参数/输入绑定 UI 字段**；动作输入由动作自身 handler 从当前项/页面上下文取得或运行时提示用户；变量模板的字段绑定声明在 `VariableTemplateTarget::Action.input_bindings` 中，不在按钮编辑区出现。
- 变量不在触发选项中；变量按钮是 `ButtonBinding::Variable { variable_key, template_key }`，由手机右键 `内联变量` 创建，模板定义在 `VariableDef.templates`。
- 页面对象独立 id；页面目标、返回均为 `ButtonBinding::Page { page_id }`，不存在 `page_entry`/`nav_back` 节点类型；返回只是页面目标选择祖先页。
- 页面可被多个按钮引用、可互指、可跨命令引用；仅禁止自指（`ButtonBinding::Page { page_id }` 等于按钮所在 `page_id` 时校验失败）。`MenuDoc::validate` 不做隐含调用栈，也不禁止页面互指。
- 动作定义仅保留有真实消费者的字段：`id/title/description/input/output/effect`；权限/确认/幂等等在具体动作实现前不预加通用字段；`effect` 用于预览 dry-run 安全。
- `MenuDoc` 不再有 `root_text`：`/start` 欢迎正文归 `/start` 页面对象；保留 `start_hint_text` 作为 `/start` 第二条输入框提示。
## 3. 阶段 0 产物与测试

| 产物 | 位置 | 说明 |
|---|---|---|
| 契约 fixtures | `crates/sousou-core/tests/fixtures/stage0/orchestration-catalog.json` | 52 个动作（覆盖 Read/Write/Payment/External 与 Data/Page/Text/Url/None 输出）、13 条入口（menu/flow/utility、bot/group/channel、Page/Action 目标）、13 个变量/模板；覆盖 ValueKind Text/Number/Bool/Select、InputSource 四类 |
| 菜单文档 fixture | `crates/sousou-core/tests/fixtures/stage0/menu-doc.json` | 4 个独立页面、13 个按钮；覆盖 Page/Action/Url/Variable 四种绑定、同一页面多按钮引用、页面互指/返回、跨命令引用、style |
| 迁移矩阵 | `crates/sousou-core/tests/fixtures/stage0/migration-matrix.json` | 旧人工同构快照 130 页 / 385 节点 / 236 动作 / 43 命令 + 19 变量模板组合 + 61 页面变量 的逐项映射，`unmapped=0` |
| 生成器 | `scripts/runtime/2026-12-26-stage0/build_stage0_artifacts.py` | 可重复生成 fixtures 与迁移矩阵；读取 `scripts/runtime/2026-12-25-menu-v4/manual-menu-snapshot.json` 与 `schema-final.json` |
| 契约集成测试 | `crates/sousou-core/tests/stage0_contracts.rs` | 6 个测试：fixture 校验/roundtrip、四种绑定覆盖、自指/旧 schema/未知字段拒绝、旧 `p:` 页 id 拒绝、变量按钮必须落在已插入变量的页面、迁移矩阵完整性与契约兼容 |

已执行验证：

```text
cargo test --offline -p sousou-core --lib action::           11 passed
cargo test --offline -p sousou-core --lib menu::contract      5 passed
cargo test --offline -p sousou-core --test stage0_contracts   6 passed
cargo test --offline -p sousou-core --quiet                   116 lib + 6 integration passed
cargo check --offline --workspace --quiet                     passed
```

## 4. 迁移矩阵覆盖结论（旧 → 新）

- **旧数据规模**：130 页 / 385 节点 / 236 动作 / 43 条命令。
- **页面**：130/130 映射；`root → cmd:bot:start`，`cmd:<command> → cmd:bot:<command>`，频道/群组 `cmd:<surface>:<command>` 保持；122 个旧 `p:<node_key>` 内部页改为独立 `page:migrated:NNNN`（不再由按钮 key 派生 id，按排序序号一次性分配）。
- **节点/按钮**：385/385 映射；页面绑定 261、变量绑定 66、动作绑定 58；对应树前缀 `页面·` 261 / `变量·` 66 / `动作·` 58。旧 `page_entry` 121 个（包括普通页面入口与有子页按钮）全部映射为 `Page` 绑定，不再区分按钮类型。
- **动作**：236/236 映射；无未映射、无无节点孤立动作。典型映射：
  - 22 个指向自身的旧 `nav_back`（标签为首页/返回首页/返回菜单）规范化为 `cmd:bot:start` 页面目标；
  - 15 个 `refresh` → 原子动作 `view.refresh`；
  - 10 个 `hot.window` 变体 → `hot.window.{today,3d,7d,30d,90d}` 原子动作；
  - 14 个 `ranking.board` 变体 → `ranking.board.<编码后的视图组合>` 原子动作；
  - 4 个 `growth.auto_self`、4 个 `me.report`、4 个 `wallet.withdraw`、3 个 `earn.*`、1 个 `bot.clone` → 对应原子动作对象；
  - 3 个固定关键词「电影」的搜索教程按钮 → 专用动作 `help.tutorial.search_movie`；
  - 66 个 `inline_variable` 节点的旧动作引用 → 变量模板绑定（模板 target 负责消费者动作）。
- **命令**：43 条旧命令全部有去向；41 条唯一新入口（`group_member/group_admin` 两条 `/report` 合并为一个 `group` + `admin_only=false` 入口实例如实记录），`/stickers` 旧占位命令标记 `retired`。
- **变量**：
  - 19 个旧视为模板组合（variable_key + template_key）全部映射，目标为 `Action` 或 `Url` 模板绑定；12 类模板目标（keyword_list / category_list / random_button / ranking_pager / recharge_amounts / share_links / official_channel_link / asset_list / asset_add_link / ad_slot_list / ad_keyword_list / ad_expiring_list）均有新声明；
  - 61 个页面插入变量全部映射到 `VariableDef` 键；producer action 分别落在明确映射（如 `hot.keywords.query`、`wallet.recharge.options`、`ads.keyword.hot.query`）或对应域 `*.page_data.read` 的迁移行动作名下（无 fallback）。
- **前端规则覆盖**：迁移矩阵为每个节点写入 `new_tree_prefix`，只出现 `页面· / 变量· / 动作·`（`链接·` 由契约 fixture 与类型覆盖）；页面引用多引用/互指/跨命令均通过新契约校验，`p:` 旧页 id 与新自指绑定均被拒绝。

## 5. 支撑后续开发的可行性审查

**结论：阶段 0 契约足以支撑后续各阶段开发；没有发现需要回退或重定架构的阻塞缺口。** 逐项核对如下：

| 后续能力 | 新契约中的承载方式 | 审查结论 |
|---|---|---|
| 动作原子化、拆 `me.recharge/ads.center/ads.keyword/wallet.withdraw` 等 | `ActionDef{id,title,input,output,effect}` + 迁移矩阵已给出每个旧动作去向；动作实现阶段为每个 id 注册 handler | 支持；需在阶段 1 实现 handler，非契约缺口 |
| 动作自带多步输入（提现/充值/广告下单） | `ActionDef.input.fields` + `PendingActionSession{action_id,step,partial_inputs,prompt_message_id,expires_at_unix_ms}`；动作自身 input handler，无 `input_flow` 契约字段 | 支持 |
| 命令只做入口 | `EntrypointSpec{command,scope,kind,target}`，`EntryTarget::Page/Action`；`Menu` 必须 target Page，`Flow` 必须 target Action；命令条目唯一键 `(scope,command)` | 支持；迁移矩阵 41 个唯一入口 + `/stickers` retired |
| 页面/按钮独立对象、多引用、互指、跨命令引用、禁自指 | `MenuDoc.pages: BTreeMap<PageId, PageDoc>` + `ButtonDoc{id,page_id,binding}`；`ButtonBinding::Page{page_id}`；`validate` 只拒绝 `page_id == button.page_id` | 支持（测试覆盖互指/多引用/跨命令/自指） |
| 新页面继承按钮标题、后续改名 | `PageDoc.title` 独立可改；按钮 `label` 独立；`页面·XX` 取 label（前端契约），页面选择器取 `PageDoc.title` | 支持 |
| 按钮四种性质与触发 | `ButtonBinding::{Page,Action,Url,Variable}`；无 `ActionVerb/ButtonSource`；无变量 trigger | 支持 |
| 右侧无动作参数层 | `ButtonBinding::Action` 只存 `action_id`；动作输入由 `ActionDef.input`/动作 handler 或变量模板 `input_bindings` 处理 | 支持 |
| 变量只投影动作输出 | `VariableDef{producer_action,fields,templates}` + `VariableTemplate.label_field` + `VariableTemplateTarget::{Action,Url,Page}` + `VariableInputBinding::{ItemField,PageContext,Literal}`；`OrchestrationCatalog::validate` 校验 producer 为 Data 输出、字段存在且类型一致、模板输入存在且允许对应来源、绑定字段存在；`MenuDoc::validate` 校验变量已插入所属页面 | 支持（复核补强后） |
| 预览 dry-run | 预览响应种类已在 §13.6 定盘（page/toast/prompt/refresh/none）；`ActionEffect` 区分 Read/Write/Payment/External 供 dry-run 路由；具体 API 类型在阶段 1 接入时落地 | 支持；未发现字段缺口 |
| 前端重建 | 契约提供 `entrypoints / actions / variables` 与全量 `MenuDoc`；fixtures 已验证所有绑定与页面引用规则 | 支持 |

### 需要注意的迁移修复点（非契约缺口）

1. **22 个旧自指 `nav_back`**：快照中这些「返回首页/首页/返回菜单」按钮实际 target 与自身页面相同，属于旧构造错误；矩阵统一规范化到 `cmd:bot:start`，阶段 1/4 应在迁移前人工抽查这 22 个页面的原生意图。
2. **旧 `me.report.weekly` / `growth.auto_self` 为 toggle 语义**：按前端无参数动作对象契约，矩阵映射为 `me.report.weekly.toggle` / `growth.auto_self.toggle` 原子动作；如产品要求显式开/关，实现时拆成 `.*.enable` / `.*.disable` 两个动作，不改契约。
3. **固定关键词搜索教程按钮**：3 个「搜电影」按钮映射为专用动作 `help.tutorial.search_movie`（动作对象自带行为，无按钮参数）；若教程改版可直接替换该动作或页面内容。
4. **群管工具命令**：迁移矩阵把 `s/so/msgrank/.../del` utility 命令映射到 `group.*` 动作 id；它们目前仍由 `group_modules` 实现，阶段 1+ 需按群管 feature 注册到 `ActionRegistry`，或在范围内单独列为迁移批次。
5. **页面变量 producer**：61 个页面变量全部有 `*.page_data.read` 或明确 producer 去向；`page_data.read` 的输入/输出字段需在对应 feature 的 `variables.rs` 中实现，不能继续留在 `menu_data.rs` 硬编码。
6. **旧 v4 MenuDoc**：阶段 0 为无破坏共存仅在 `menu/mod.rs` 挂载 `pub mod contract`，未替换旧 `menu::doc`/运行时。阶段 1–5 迁完旧壳删除后，才把 `menu::contract` 提升为唯一 `menu` 模型。
7. **预览响应 Rust 类型**：Stage 0 只冻结 `ActionEffect` 与 §13.6 的协议口径；`page/toast/prompt/refresh/none` 的 HTTP 响应结构在阶段 1 实现 `menu-preview` 时补成 serde 类型，并补契约测试。

## 6. 旧代码基线（后续结构门禁的起始值）

阶段 0 未删除旧实现；以下为当前代码仓（排除 `docs/`、`target/`、`AGENTS.md`、`PROJECT_STATE.md`）的旧符号命中基线，阶段 5 收尾门禁要求全部归零：

```text
button_registry 6 | ButtonSource 19 | ActionVerb 60 | PromptSpec 27 | InputKind 36
PromptInput 5 | CapabilityModule 28 | CapabilityManifest 52
menu_data:: 17 | dispatch::dispatch_action|match req.capability 4
internalPageKey|p:{ 35 | node.source|.source === 34
inferSourceFromAction|actionForRegistryItem|registryItemsByCategory 14
```

这些命中在阶段 1–5 中按领域纵线逐步删除；阶段 0 只冻结新契约，不回填旧实现。
补充说明（阶段 0 完成时确认）：

8. **群组/频道命令页面**：旧快照只有 BOT 的 8 个命令页（`root` + 7 个 `cmd:*`），没有 `cmd:group:config` / `cmd:channel:config` 的 PageDoc；新契约允许 `kind=menu` 入口的 Page target 暂不存在（对应“引用回复后才创建唯一页面”），迁移矩阵仍记录其目标 page id，阶段 4 需在迁移/重建菜单时为其创建页面对象或由编辑器引用回复创建。
9. **完整核心测试**：`cargo test --offline -p sousou-core` 共 116 个库测试 + 6 个 `stage0_contracts` 集成测试全部通过；`cargo check --offline --workspace` 通过（阶段 1 最低骨架接线后复跑）。
> 阶段 2 进展：52 个冻结动作均已注册，registry 与 fixture 的 `ActionDef` 逐字段一致；变量/页面投影与旧壳清理继续后续阶段。
