# 检查规范（我们怎么确认「真的做对了」）

> 状态：**现行（2026-12-29 建）**。回答一个问题：**改完东西，凭什么说它是对的？**
> 配套：`docs/alignment-checklist.md`（**缺口台账**，记「还没做到什么」）、
> `docs/code-quality-standard.md` §10（**标准怎么验**，本文是它的执行口径）、`AGENTS.md`（**提交前必过**）。
> 本文只管**查的规矩**，不管「该怎么写」（那是 `code-quality-standard.md`）。

## 0. 三句话

1. **先有判据，再动手**：一件事开干前先写清「怎么算过」；说不清就是还不该动手。
2. **能机器卡的，不靠人眼**：一条规矩若没守卫 / CI / 测试拦住，它就只是建议（`code-quality-standard.md` §10 同此口径）。
3. **不许把红说成绿**：跑不了就说跑不了，偶发红就说偶发红；只有「命令 + 输出」才能叫验过。

## 1. 四个检查时机（按发生频率排序）

| 时机 | 必须做 | 判据 |
|---|---|---|
| **动手前（基线）** | 看 `git status` / `HEAD` + 跑一次基线测试 | 工作区干净或只剩自己的改动；基线绿 |
| **改完一个逻辑单元** | `cargo check -p <crate>` | 无 error（不要每改一行就全量编） |
| **提交前** | `cargo check --workspace` + `cargo nextest run --offline --workspace` + 守卫 | 全绿，且无新增白名单 |
| **改完文档 / 契约** | 链接扫描 + 交叉引用核对 + 冲突检查（§4） | 0 dead link；无自相矛盾；与已冻结契约不打架 |

### 1.1 动手前的「现场确认」（两窗口并行时必须）

```bash
git log --oneline -3 && git status --short
```

- 有别人的未提交改动 → **不碰那些文件**，只改自己的。
- 提交只 `git add <自己的路径>`；**永远不要 `git add -A` / `git commit -a`**（会把另一个窗口的半成品卷进来）。

### 1.2 基线命令（本机口径）

```bash
# 全量（约 570 条，约 20s）
cargo nextest run --offline --workspace

# 单 crate
cargo nextest run --offline -p sousou-core --test core_contract   # 架构守卫
cargo nextest run --offline -p <crate>

# 类型检查
cargo check --workspace
```

> 本机装了 `cargo-nextest`；`--doc` 测试它跑不了，得用 `cargo test --doc`。

## 2. 五层检查（从硬到软）

| 层 | 是什么 | 谁执行 | 不过怎么办 |
|---|---|---|---|
| **① 编译** | `cargo check` / `cargo clippy -D clippy::too_many_arguments` | CI | 阻断：改到过 |
| **② 测试** | 单测 + `*_contract` + scenario | CI | 阻断：改到过 |
| **③ 守卫** | `core_contract` 的 30+ 条架构守卫 | CI（`Architecture guard tests` 步骤） | 阻断：改到过或删白名单行 |
| **④ 文档一致性** | 本文 §4 的三条（链接 / 交叉引用 / 冲突） | 人（无守卫，只能人查） | 阻断：改到过 |
| **⑤ 判据** | §0 的「先有判据」：这件事怎么算过 | 人 | 没有判据 = 还没开工 |

**只有 ①–③ 是机器卡的硬约束；④⑤ 靠人，所以要写进提交说明和回报里。**

## 3. 什么算「验过了」（判据模板）

每件事的**验收判据**必须能被第三个人复现。三选一（或组合）：

- **命令 + 输出**：`cargo nextest run --offline -p sousou-core --test core_contract` → `34 passed`
- **可核的断言**：全仓 markdown 链接扫描 → `dead link: 0`
- **可对比的事实**：改前/改后同一输入的输出一致（行为不变类）

**不算验过**：
- 「我看了下应该没问题」「应该能跑」
- 「本地绿了但 CI 我不看」→ 推送后必须看 CI 结论（见 §5）
- 「有个测试红了，大概不是我的事」→ 必做 §5.2 的归因

## 4. 文档/契约改动的三项检查（本轮已踩过坑）

改 `docs/` 下任何契约，**必查三条**：

### 4.1 链接不悬空

```bash
python - <<'PY'
import io, os, re, glob
bad=[]
for f in glob.glob('docs/**/*.md', recursive=True) + ['AGENTS.md','PROJECT_STATE.md','README.md']:
    base=os.path.dirname(f)
    t=io.open(f,encoding='utf-8').read()
    for m in re.finditer(r'\]\(([^)#]+?)(?:#[^)]*)?\)', t):
        tgt=m.group(1).strip()
        if tgt.startswith(('http://','https://','mailto:')): continue
        if not os.path.exists(os.path.normpath(os.path.join(base,tgt))): bad.append((f,tgt))
print('dead links:', len(bad)); print(*bad[:10], sep='\n')
PY
```

### 4.2 本文件内的 § 交叉引用不悬空

```bash
python - <<'PY'
import io, re
t=io.open('docs/你的文档.md',encoding='utf-8').read()
secs={m.group(1) for m in re.finditer(r'^#+\s+(\d+(?:\.\d+)?)', t, re.M)}
refs=set(re.findall(r'§(\d+(?:\.\d+)?)', t))
print('dangling:', sorted(refs-secs))
PY
```

> `§x.y` 若指向**别的**文档（如 `code-quality-standard.md` §3.6）不算悬空，但必须在该处点名是哪份文档。

### 4.3 与已冻结契约不打架（最省事、最容易漏的一条）

改完先 grep 关键名词，看有没有和别的现行契约说法相反：

```bash
grep -rn "你新写的字段名\|你新定的类型名" docs/*.md | grep -v 你改的文档
```

**真实踩过的坑**：新契约写了 `menus.brand_latin`，而 `menu-brand-contract.md` 已冻结「删 `latin`，`{英文}` 展开成 `brand_name`」——**冲突**。

**冲突的处置（两种，选一，别含糊）**：

- **新契约覆盖旧契约**：在旧文档头部加一行
  `> **YYYY-MM-DD 起方向被 <新文档> 取代**：<具体是哪几条要改>；实施完成前本文仍描述现状。`
- **旧契约仍为准**：改新契约，向旧契约对齐。

## 5. 红灯（失败）处置

### 5.1 提交前红

改到绿再提交。**不许**用「先提交、CI 再修」的方式把红带进 `main`。

### 5.2 推送后 CI 红

必须做**归因**，结论只有两种：

1. **是我改坏的** → 立刻修（或在提交说明里写明回滚）。
2. **不是我的改动**（旧的红 / 偶发）→ 必须给出证据，且在回报里说清：
   - 失败用例名 + 断言差（`left` / `right`）
   - 本地同一用例跑过没有
   - 同一文件此前有无同类失败（查最近几次 CI）

> **真实例子（2026-12-29）**：`pipeline_golden::golden_search_pipeline_safe_ios_and_next_page` 浮点比较
> `0.916509` vs `0.920115` 失败；同文件 `../full_access_snapshot` 在更早的 CI 也失败过（`0.900093` vs `0.896488`）；
> 本地重跑 2/2 通过 → 判为**旧有偶发**（flaky）。随后 rerun CI 通过。
> **此时不许写「CI 过了」当自己通过了**，要写「首次红 → 归因为偶发 → rerun 通过」。

### 5.3 偶发（flaky）的登记规矩

- 偶发测试**不许靠重跑掩盖**；发现即记一行（`docs/tech-debt.md` 或 `alignment-checklist.md`）。
- 偶发一次以上 → 视同技术债：要么修成确定性断言（如容差 / 取整），要么登记 TD。
- 守卫类测试**没有偶发**：守卫红 = 真的违规。

## 6. 回报格式（交付时必带）

按 `AGENTS.md` §「中文、简洁、先结论后证据」，回报固定四段：

```
1. 改了什么      —— 文件 + 一句话；多个 commit 列 hash
2. 怎么验的      —— 命令 + 数字（哪些 passed / dead link 0 / 守卫 34/34）
3. CI            —— run id + 结论；若红过，写清归因与 rerun
4. 还欠什么      —— 没做的、待你拍板的、已知风险（没有就写「无」）
```

**不写「应该没问题」**；**不写「可能还需要」**；数字要能对上命令输出。

## 7. 审查（review）姿势

- **审查 = 对照判据逐条核**，不是通读一遍说「挺好」。
- 优先查这四样：① 判据有没有被真的满足；② 有没有和别的契约/守卫冲突；③ 有没有漏改的引用（路径 / 类型名 / 数字）；④ 有没有「口头承诺」混进结论。
- 发现不一致 → **说出来并给出两种修法**（改新 / 改旧），别自己默默选一种。
- 审查是**有界**的：一次审查只覆盖本次改动的范围 +「它牵动的 P0 冲突」，不顺手重构别的。

## 8. 不该做的检查（避免形式主义）

- **不要**每改一行就全量编译（`AGENTS.md` §迭代节奏）。
- **不要**为凑「检查过」跑无关命令（如改文档跑 `cargo test --workspace` 44s）。
- **不要**全量 `cargo fmt`（仓库基线不是全绿）。
- **不要**在没判据的情况下「先做起来再看」。
- **不要**把「加了守卫」当「已经正确」——守卫只保证它自己那一条。

## 9. 与其它文档的分工

| 文档 | 管什么 | 不管什么 |
|---|---|---|
| `docs/verification-norm.md`（本文） | **怎么检查、怎么算过、红了怎么办** | 该写成什么样 |
| `docs/code-quality-standard.md` | 代码该怎么写（四层 / 布局 / 拆分 / 命名） | 怎么检查（该文 §10 只有指针，执行靠本文） |
| `docs/alignment-checklist.md` | 「还没做到什么」的缺口台账 | 怎么判定（引用本文） |
| `docs/tech-debt.md` | 已登记的债（含偶发测试） | 检查流程 |
| `AGENTS.md` | 提交前必过、构建命令速查 | 本地的审查流程 |
