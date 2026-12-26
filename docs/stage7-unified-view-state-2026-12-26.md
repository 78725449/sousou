# 阶段 7 · 三栏联动统一视图状态机（2026-12-26）

> 目标：解决左树、手机、右侧面板对页面/按钮点击后不同步的问题。数据源原本唯一（`MenuDoc`），但交互状态存在多份（`selectedPageId`、`previewPageId`、`selectedButtonId`、`expandedPaths`），由不同事件入口分别修改，导致三处派生结果漂移。

## 1. 统一状态模型

`menu_editor/state.js` 现在只保留一套页面/选择状态：

```text
editorState
├─ doc                     唯一业务文档 MenuDoc
├─ catalog                 命令/动作/变量目录
├─ channelTab              当前渠道
├─ command                 当前命令
├─ currentPageId           唯一当前页面（手机/右侧/左树共同依据）
├─ selectedButtonId        当前选中按钮（可选）
├─ expandedPaths           每命令一条展开路径（纯左树显示状态）
├─ previewForPageId        仅标识 preview 缓存属于哪个页面
└─ docVersion              本地编辑版本号（防保存响应覆盖新编辑）
```

`deriveView()` 是唯一派生入口：

```text
currentPage = pageById(currentPageId)
currentButtons = buttonsOfPage(currentPageId)
selectedButton = buttonById(selectedButtonId)
```

左树、手机、右侧面板都从 `deriveView()` / `currentPageId` / `selectedButtonId` 读取，不再各自推导所属页面。

## 2. 统一动作与入口收敛

| 动作 | 语义 | 调用入口 |
|---|---|---|
| `navigateToPage(pageId)` | 切换当前页、清空按钮选择、自动展开左树目标路径、必要时切命令/渠道 | 手机左键页面按钮、左树 `页面·XX` 行、左树 `📄正文`、手机页面空白区、新建页面后的 reveal |
| `selectCommandPage(command)` | 选择命令入口页（无页面时清空手机/右侧页面）；不强制展开 | 左树命令点击、渠道切换、手机输入命令路由 |
| `selectButton(buttonId)` | 选中按钮（不执行！），当前页切到按钮所属页，左树自动展开并定位按钮 | 右侧按钮条左键、手机右键、左树按钮行左键/右键、右键按钮条 |
| `activateButton(buttonId)` | 只由手机左键调用；页面按钮转 `navigateToPage`，动作/链接/变量走对应预览 | 手机按钮左键 |
| `setBranchPath(commandKey, path, open)` | 只改左树展开/收起，不影响手机与右侧 | 左树箭头 |
| `previewAction(actionId)` | 统一 dry-run 结果处理，不改选中/页面 | 手机动作/变量按钮预览 |

关键消除项：
- 删除 `selectedPageId`、`previewPageId` 双页面状态与 `keepPreview/reveal:false` 分支；
- 右侧中部按钮条点击只调用 `selectButton`，不再执行/打开目标页；
- 左树 `页面·` 行点击改走 `navigateToPage`，目标页在左树展开并高亮 `📄正文`；
- 命令激活条件修正为：当前页确实是该命令入口页且没有按钮选中，避免 `/start` 在显示子页时假高亮。

## 3. 三处联动验收矩阵

| 操作 | 手机 | 左侧树 | 右侧面板 |
|---|---|---|---|
| 手机左键页面按钮 | 进入目标页 | 展开路径，`📄正文` 行高亮 | 目标页页面区 + 目标页按钮条，下部隐藏 |
| 手机左键动作/链接/变量按钮 | 停留当前页并预览/选中 | 展开路径并高亮按钮 | 所属页 + 按钮配置（变量下部隐藏） |
| 手机右键按钮 | 不回目标页，停留/回到所属页选中 | 展开路径并高亮按钮 | 所属页 + 按钮配置 + 菜单 |
| 左键左树命令 `/xx` | 命令入口页（无页面则只显示命令气泡） | 命令行高亮，保持原有折叠 | 入口页页面区/按钮条 |
| 左键左树 `页面·XX` | 进入目标页 | 目标页 `📄正文` 高亮 | 目标页整区 |
| 左键左树动作/链接/变量行 | 回到按钮所属页，按钮高亮 | 按钮行高亮 | 所属页 + 按钮配置 |
| 点左树箭头 | 不变 | 仅展开/收起 | 不变 |
| 右侧按钮条左键 | 所属页并高亮该按钮，不执行/不跳转 | 展开路径并高亮该按钮行 | 所属页 + 按钮配置 |
| 右键按钮条 | 同上并弹菜单 | 同上 | 同上 |

补充：变量按钮在手机中展开的多项现在全部可点击/可右键；编辑器选中时仅首个数据项显示 `is-selected`，避免整个网格全部描边。

## 4. 预览与保存一致性

- `markChanged()` 递增 `docVersion` 并立即清空 `preview` 缓存，手机先按本地文档渲染，保存成功后再异步刷新 dry-run 结果，避免旧预览覆盖新正文。
- `saveNow()` 记录发送时的 `docVersion`；若响应返回前又有新编辑，不把旧响应文档覆盖本地文档，而是重新排队保存。
- `refreshPreview()` 绑定 `currentPageId` 与 `previewForPageId`，旧页请求返回时丢弃，避免 A 页数据落到 B 页。

## 5. 验证

- Playwright `qa-sync-audit.cjs`：手机左键“发现”后左树 `📄正文`、手机发现页、右侧发现页一致；左树 `页面·发现` 行点击一致；左树 `动作·今天` 点击后手机热搜榜/按钮“今天”高亮、左树 `动作·今天`、右侧热搜榜与“今天”配置一致。
- Playwright `qa-stage4-page-flow.cjs`：进入发现后右侧“返回”按钮条点击停留发现、不跳页；左树 `页面·返回` 高亮、手机与按钮条“返回”高亮、下部配置出现；console/http error 均 0。
- Playwright `qa-variable-select.cjs`：`分类列表` 变量按钮选中后手机仅首个分类项高亮，树/条高亮，下部隐藏。
- Playwright `qa-sync-matrix.cjs`：命令点击 `/hotkeys`、变量按钮、群组 `/config` 引用回复前后三处一致，console error 0。
- JS `node --check` 全通过；Rust 工作区测试 64 套件保持 0 失败。
