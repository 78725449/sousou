//! 「命令是主体」契约的守卫（docs/command-subject-contract.md §6.1）。
//!
//! §6.1 约定：步骤 1（地基）挂守卫 5 —— `every_command_has_a_flow`。
//! 后面按 §11 步骤 2/3/7/10 继续往本文件挂（11/16、6、7–10、12–14）。
//!
//! 写法与 `architecture_layers.rs` 同风格：**扫源码文本**，不依赖跨 crate 引用
//! （core 的测试目标不能依赖 sousou-bot，避免环）。

use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .map(Path::to_path_buf)
        .expect("workspace root")
}

/// 抽字符串字面量：`key: "..."` 里的 `...`。
fn literals(body: &str, key: &str) -> Vec<String> {
    let needle = format!("{key}: \"");
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(pos) = rest.find(&needle) {
        let after = &rest[pos + needle.len()..];
        let Some(end) = after.find('"') else { break };
        out.push(after[..end].to_string());
        rest = &after[end..];
    }
    out
}

/// 收集 `commands/` 目录下的所有 `.rs` 文本（registry + 每条命令的目录）。
fn command_sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, out: &mut Vec<(String, String)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
                if let Ok(text) = std::fs::read_to_string(&p) {
                    out.push((p.to_string_lossy().to_string(), text));
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(&commands_dir(), &mut out);
    out
}

fn commands_dir() -> PathBuf {
    workspace_root()
        .join("crates")
        .join("sousou-bot")
        .join("src")
        .join("commands")
}

/// §6 约束 5：每条命令必须有一个 `flow`，且该 flow 必须在流程注册表里（悬空即 fail）。
///
/// 扫描 —— **整个 `commands/` 目录**（registry.rs 只有 `help::command()` 这类调用，
/// 真正的 `flow:` / `id:` 字面量在每条命令自己的目录里）。
#[test]
fn every_command_has_a_flow() {
    let sources = command_sources();
    if sources.is_empty() {
        return; // 地基之前不误报
    }

    let mut declared: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut referenced: Vec<String> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for (_path, text) in &sources {
        for id in literals(text, "id") {
            declared.insert(id);
        }
        for flow in literals(text, "flow") {
            // 表驱动模块（`flow: "x"` 表项 + `id: m.flow.into()`）：flow 字面量本身
            // 就是声明（FlowDef 的 id 来自它，不是字面量），既引用也声明。
            if text.contains("id: m.flow.into()") {
                declared.insert(flow.clone());
            }
            referenced.push(flow);
        }
        for name in literals(text, "name") {
            names.push(name);
        }
    }

    let mut violations = Vec::new();
    for flow in &referenced {
        if !declared.contains(flow) {
            violations.push(flow.clone());
        }
    }
    assert!(
        violations.is_empty(),
        "这些命令的 `flow` 在 commands/ 里查不到（§6 约束 5：命令必须有一个 flow、不得悬空）：{violations:?}"
    );

    // 命令必须有 `name`（`CommandSpec.name` 是路由键，空 = 悬空命令）。
    assert!(
        !names.iter().any(|n| n.trim().is_empty()),
        "commands/ 里存在空 `name` 的命令"
    );
}

// ---------------------------------------------------------------------------
// §6.1 步骤 2 挂守卫 11：`start_flow_steps_are_valid`
// ---------------------------------------------------------------------------

/// 从 `start_flow` 的 payload（`entry(kind = start_flow)` 的 ref，存的是 JSON 列表）
/// 读出 `StartStep` 列表。这里只测**数据规则本体的唯一实现**
/// （`sousou_core::flow::start`），不依赖 sousou-bot 的运行时。
#[test]
fn start_flow_steps_are_valid() {
    use sousou_core::flow::start::{validate_start_commands, validate_start_steps};
    use sousou_core::flow::{CommandSpec, EntryScope, StartStep};

    // 结构规则：welcome 最前且唯一、home 最多一次、command 非空。
    assert!(validate_start_steps(&[StartStep::Welcome, StartStep::Home]).is_ok());
    assert!(validate_start_steps(&[StartStep::Home]).is_ok());
    assert!(
        validate_start_steps(&[StartStep::Home, StartStep::Welcome])
            .unwrap_err()
            .iter()
            .any(|e| e.contains("最前"))
    );
    assert!(
        validate_start_steps(&[StartStep::Welcome, StartStep::Welcome])
            .unwrap_err()
            .iter()
            .any(|e| e.contains("只能有一条"))
    );
    assert!(
        validate_start_steps(&[StartStep::Home, StartStep::Home])
            .unwrap_err()
            .iter()
            .any(|e| e.contains("home"))
    );
    assert!(
        validate_start_steps(&[StartStep::Command { command: "  ".into() }])
            .unwrap_err()
            .iter()
            .any(|e| e.contains("不能为空"))
    );

    // 引用规则：命令必须存在、scope=bot、admin_only=false。
    let bot = CommandSpec {
        name: "rank".into(),
        aliases: vec![],
        scope: EntryScope::Bot,
        admin_only: false,
        description: "x".into(),
        flow: "rank.flow".into(),
    };
    let steps = vec![StartStep::Command { command: "rank".into() }];
    assert!(validate_start_commands(&steps, &[bot.clone()]).is_ok());

    let mut group = bot.clone();
    group.name = "warn".into();
    group.scope = EntryScope::Group;
    assert!(validate_start_commands(
        &[StartStep::Command { command: "warn".into() }],
        &[group]
    )
    .unwrap_err()
    .iter()
    .any(|e| e.contains("scope")));

    let mut admin = bot.clone();
    admin.name = "cfg".into();
    admin.admin_only = true;
    assert!(validate_start_commands(
        &[StartStep::Command { command: "cfg".into() }],
        &[admin]
    )
    .unwrap_err()
    .iter()
    .any(|e| e.contains("admin_only")));

    assert!(validate_start_commands(
        &[StartStep::Command { command: "missing".into() }],
        &[bot]
    )
    .unwrap_err()
    .iter()
    .any(|e| e.contains("不存在")));
}

// ---------------------------------------------------------------------------
// §6.1 步骤 2 挂守卫 16：裸 `/start` 走 `start_flow`；payload 优先
// ---------------------------------------------------------------------------

#[test]
fn bare_start_uses_start_flow_and_payload_beats_it() {
    use sousou_core::flow::start::bare_start_uses_start_flow;

    assert!(bare_start_uses_start_flow(None));
    assert!(bare_start_uses_start_flow(Some("")));
    assert!(bare_start_uses_start_flow(Some("   ")));
    assert!(!bare_start_uses_start_flow(Some("ref_123")));
    assert!(!bare_start_uses_start_flow(Some("hot")));
}


// ---------------------------------------------------------------------------
// §6.1 步骤 3 起挂守卫 6：`every_flow_has_a_scenario`
// ---------------------------------------------------------------------------

/// §6 约束 6：每条 flow 至少 1 条 scenario 测试。
///
/// 扫 `crates/sousou-bot/tests/sousou_bot_contract/` 的测试源码：每个 flow id
/// 必须作为字符串出现在某个测试文件里（= 有 scenario 提到它）；同时命令注册表里
/// 引用的每个 flow 都必须有对应的 scenario。
#[test]
fn every_flow_has_a_scenario() {
    let root = workspace_root();
    let commands_dir = root.join("crates").join("sousou-bot").join("src").join("commands");
    let tests_dir = root
        .join("crates")
        .join("sousou-bot")
        .join("tests")
        .join("sousou_bot_contract");

    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
                out.push(p);
            }
        }
    }

    // 收集所有 flow id（`FlowDef { id: "..." }` 的 id 字面量）与命令引用的 flow。
    let mut sources = Vec::new();
    walk(&commands_dir, &mut sources);
    let mut all_text = String::new();
    for p in &sources {
        if let Ok(t) = std::fs::read_to_string(p) {
            all_text.push_str(&t);
            all_text.push('\n');
        }
    }
    // flow id：出现在 `id: "xxx"` 的字面量（含 help.show 等）。
    let mut flow_ids = std::collections::BTreeSet::new();
    for id in literals(&all_text, "id") {
        if id.contains('.') || id.contains('_') {
            flow_ids.insert(id);
        }
    }
    let referenced: std::collections::BTreeSet<String> =
        literals(&all_text, "flow").into_iter().collect();
    // 有场景的集合：扫 tests 下所有 rs 文本（断言 flow id 出现在测试里）。
    let mut test_text = String::new();
    let mut test_files = Vec::new();
    walk(&tests_dir, &mut test_files);
    for p in &test_files {
        if let Ok(t) = std::fs::read_to_string(p) {
            test_text.push_str(&t);
            test_text.push('\n');
        }
    }

    let mut missing: Vec<String> = Vec::new();
    for flow in referenced.iter().chain(flow_ids.iter()) {
        if !test_text.contains(flow) {
            missing.push(flow.clone());
        }
    }
    missing.sort();
    missing.dedup();
    assert!(
        missing.is_empty(),
        "这些 flow 在 tests/sousou_bot_contract 里没有 scenario（§6 约束 6：每条 flow 至少 1 条 scenario）：{missing:?}"
    );
}

// ---------------------------------------------------------------------------
// 流程骨架自检（`sousou_core::flow::validate::validate_flow`）
// ---------------------------------------------------------------------------

/// `validate_flow` 是 flow 结构的唯一自检实现：step id 唯一、`next` 指向存在、
/// `Call` 有 action、`steps` 非空。`FlowEngine::new` 在启动期调它。
#[test]
fn validate_flow_catches_broken_skeletons() {
    use sousou_core::flow::validate::validate_flow;
    use sousou_core::flow::{AskStep, CallStep, FlowDef, FlowStep, ShowStep};

    let ok = FlowDef {
        id: "ok.flow".into(),
        steps: vec![
            FlowStep::Ask(AskStep { id: "a".into(), next: Some("b".into()) }),
            FlowStep::Show(ShowStep { id: "b".into(), next: None, buttons: vec![] }),
        ],
    };
    assert!(validate_flow(&ok).is_ok());

    let dup = FlowDef {
        id: "dup.flow".into(),
        steps: vec![
            FlowStep::Show(ShowStep { id: "a".into(), next: None, buttons: vec![] }),
            FlowStep::Show(ShowStep { id: "a".into(), next: None, buttons: vec![] }),
        ],
    };
    assert!(validate_flow(&dup).is_err(), "step id 重复必须被拒");

    let dangling = FlowDef {
        id: "dangling.flow".into(),
        steps: vec![FlowStep::Show(ShowStep { id: "a".into(), next: Some("nope".into()), buttons: vec![] })],
    };
    assert!(validate_flow(&dangling).is_err(), "next 指向不存在的 step 必须被拒");

    let no_action = FlowDef {
        id: "no_action.flow".into(),
        steps: vec![FlowStep::Call(CallStep { id: "c".into(), action: String::new(), next: None })],
    };
    assert!(validate_flow(&no_action).is_err(), "Call 没有 action 必须被拒");

    assert!(validate_flow(&FlowDef { id: "empty.flow".into(), steps: vec![] }).is_err());
}

// ---------------------------------------------------------------------------
// §6.1 步骤 7 挂守卫 7–10；步骤 10 挂守卫 12–14
// ---------------------------------------------------------------------------

fn walk_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            walk_rs(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

fn bot_src() -> PathBuf {
    workspace_root().join("crates").join("sousou-bot").join("src")
}

/// 逐行去掉行注释后的源码（`//` 起头），用于「非注释」扫描。
fn code_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim())
        .filter(|l| !l.starts_with("//"))
        .map(str::to_string)
        .collect()
}

/// §6 约束 7：覆盖键（`copy_override.field`）只能取 §13.1 定死的七个字段。
///
/// 唯一来源是 `sousou_core::flow::OverrideField` 的 `parse` —— 这里锁死它的
/// 取值集合，新增字段必须先改守卫（= 改 §13.1 表）。
#[test]
fn copy_override_keys_match_declared_steps() {
    use sousou_core::flow::{OverrideField, OverrideTarget};
    let fields = [
        "description", "entry_hint", "title", "prompt", "placeholder", "hint", "label",
    ];
    for f in fields {
        assert!(OverrideField::parse(f).is_some(), "§13.1 字段 `{f}` 必须可解析");
    }
    assert!(OverrideField::parse("bogus").is_none(), "未知字段必须被拒");
    assert!(OverrideField::parse("").is_none());

    let targets = ["command", "step", "button"];
    for t in targets {
        assert!(OverrideTarget::parse(t).is_some(), "§13.1 target `{t}` 必须可解析");
    }
    assert!(OverrideTarget::parse("page").is_none(), "`page` 不是覆盖目标（§12 不新增页面概念）");
    assert!(OverrideTarget::parse("bogus").is_none());
}

/// §6 约束 8：`scope` / `admin_only` 只在 `CommandSpec` 声明一处。
///
/// 扫描 `commands/` 目录：每个 `CommandSpec { ... }` 字面量（跳过函数返回类型
/// `-> CommandSpec {`）必须带 `scope:` 与 `admin_only:`；别处（`flows/` /
/// `handlers/`）不得再构造 `CommandSpec`（命令声明只在一处）。
#[test]
fn command_scope_declared_once() {
    let commands = command_sources();
    let mut declared = 0usize;
    for (_path, text) in &commands {
        let code = code_lines(text).join("\n");
        // 真正的构造字面量：`= CommandSpec {` / `CommandSpec {` 但**不是** `-> CommandSpec {`。
        let blocks = code
            .match_indices("CommandSpec {")
            .filter(|(idx, _)| {
                let before = &code[..*idx];
                !before.trim_end().ends_with("->")
            })
            .count();
        let scopes = code.matches("scope:").count();
        let admin_onlys = code.matches("admin_only:").count();
        declared += blocks;
        if blocks > 0 {
            assert!(
                scopes >= blocks && admin_onlys >= blocks,
                "commands/ 里有 CommandSpec 块缺少 scope/admin_only 声明（§6 约束 8）：\n{code}"
            );
        }
    }
    assert!(declared > 0, "commands/ 里一条 CommandSpec 都没有");

    // `flows/` 与 `handlers/` 不得再构造 `CommandSpec {`（命令声明只在一处）。
    let mut other = Vec::new();
    walk_rs(&bot_src().join("flows"), &mut other);
    walk_rs(&bot_src().join("handlers"), &mut other);
    let mut offenders = Vec::new();
    for p in &other {
        if let Ok(text) = std::fs::read_to_string(p) {
            // 只看生产代码：`#[cfg(test)] mod tests` 之后是测试夹具，不算声明。
            let prod = text.split("#[cfg(test)]").next().unwrap_or(&text);
            let code = code_lines(prod).join("\n");
            for (idx, _) in code.match_indices("CommandSpec {") {
                if !code[..idx].trim_end().ends_with("->") {
                    offenders.push(p.display().to_string());
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "`CommandSpec` 只能在 `commands/` 里声明一次（§6 约束 8），发现重复构造：\n{}",
        offenders.join("\n")
    );
}

/// §6 约束 9：同一 `ActionId` 不得写两份实现（`features/` 里 `ActionId::new`
/// 字面量必须唯一）。
#[test]
fn one_action_one_implementation() {
    let mut files = Vec::new();
    walk_rs(&bot_src().join("features"), &mut files);
    let mut seen: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    let mut dups = Vec::new();
    for p in &files {
        let text = std::fs::read_to_string(p).unwrap_or_default();
        let code = code_lines(&text).join("\n");
        let mut rest = code.as_str();
        while let Some(pos) = rest.find("ActionId::new(\"") {
            let after = &rest[pos + "ActionId::new(\"".len()..];
            let Some(end) = after.find('"') else { break };
            let id = &after[..end];
            match seen.get(id) {
                Some(prev) => dups.push(format!("`{id}` in {}（也见 {prev}）", p.display())),
                None => {
                    seen.insert(id.to_string(), p.display().to_string());
                }
            }
            rest = &after[end..];
        }
    }
    assert!(
        dups.is_empty(),
        "同一个 ActionId 被写了两份实现（§6 约束 9）：\n{}",
        dups.join("\n")
    );
}

/// §6 约束 10：按钮的 `Command(name)` 必须能在注册表里查到（悬空 fail）。
///
/// 扫描 `commands/` 目录里 `ButtonBinding::Command { ... }` / `"command": "..."`
/// 风格的字面量，与 `name: "..."` 命令名对照。
#[test]
fn button_command_refs_resolve() {
    let sources = command_sources();
    let mut names: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut refs: Vec<String> = Vec::new();
    for (_path, text) in &sources {
        for n in literals(text, "name") {
            if !n.contains('.') {
                names.insert(n);
            }
        }
        // `ButtonBinding::Command { command: "xxx" }` 的字面量。
        let mut rest = text.as_str();
        while let Some(pos) = rest.find("ButtonBinding::Command") {
            let after = &rest[pos..];
            let Some(brace) = after.find('{') else { break };
            let body_end = after[brace..].find('}').map(|i| brace + i).unwrap_or(after.len());
            let body = &after[brace..body_end];
            if let Some(lit) = literals(body, "command").into_iter().next() {
                refs.push(lit);
            }
            rest = &after[brace.max(1)..];
        }
    }
    let missing: Vec<String> = refs
        .iter()
        .filter(|r| !names.contains(r.as_str()))
        .cloned()
        .collect();
    assert!(
        missing.is_empty(),
        "按钮指向的命令在注册表里查不到（§6 约束 10）：{missing:?}"
    );
}

/// §6 约束 12：禁止回归 —— 没有「页面」概念、没有内存会话。
///
/// 扫描全仓 `.rs` 源码（非注释行）：不得出现 `ButtonBinding::Page`、
/// `PageDoc`、`EntryTarget::Page`、`PendingActionSessions`（定义或使用），
/// 也不得在 `sousou-core` 的公开 API 中出现 `MenuDoc`（只允许注释提及）。
#[test]
fn no_page_concept_regression() {
    let root = workspace_root();
    let mut files = Vec::new();
    walk_rs(&root.join("crates"), &mut files);
    let forbid = [
        "ButtonBinding::Page",
        "EntryTarget::Page",
        "PendingActionSessions",
        "pub struct MenuDoc",
        "pub struct PageDoc",
        // 2026-12-30 清掉的 page/button 时代类型（无生产消费者）
        "pub struct PageId",
        "pub struct ButtonId",
        "pub fn is_valid_page_id",
        "pub fn is_valid_button_id",
        "pub fn with_menu_source",
        "pub fn with_node_id",
        "pub fn with_node_key",
        // 2026-12-30 清掉的「命令入口表」旧形状（无生产消费者）
        "pub struct EntrypointSpec",
        "pub enum EntryTarget",
        "pub enum CommandKind",
        "pub struct OrchestrationCatalog",
    ];
    let mut offenders = Vec::new();
    for p in &files {
        // 本文件（守卫自己）与 `architecture_layers` 的白名单里可能写这些字面量。
        let s = p.to_string_lossy();
        if s.contains("command_contract.rs") || s.contains("architecture_layers.rs") {
            continue;
        }
        let text = std::fs::read_to_string(p).unwrap_or_default();
        for line in code_lines(&text) {
            for needle in forbid {
                if line.contains(needle) {
                    offenders.push(format!("{}: {}", p.display(), line));
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "「页面」概念 / 内存会话回归（§6 约束 12）：\n{}",
        offenders.join("\n")
    );
}

/// §6 约束 13：`ActionEnv` 里没有会话状态字段（不许动作自存）。
#[test]
fn action_env_has_no_session_state() {
    let path = bot_src().join("actions").join("mod.rs");
    let text = std::fs::read_to_string(&path).expect("actions/mod.rs");
    let start = text.find("pub struct ActionEnv").expect("ActionEnv struct");
    let rest = &text[start..];
    let end = rest.find("\n}").expect("ActionEnv end");
    let body = &rest[..end];
    for needle in ["session", "Session", "PendingAction", "draft", "Draft"] {
        assert!(
            !body.contains(needle),
            "`ActionEnv` 出现会话/草稿状态字段 `{needle}`（§6 约束 13：会话只走 Session，动作不许自存）\n{body}"
        );
    }
}

/// §6 约束 14：`callback_data` 只能由运行时令牌生成（`t:<token>`）或
/// `c:<command>`（命令按钮）—— 不允许把任意文本拼进去。
///
/// 扫 `InlineKeyboardButton::callback(` 的出现位置：只允许这 5 个具名出处
/// （令牌 / 命令 / 分页 / 旧页兼容），新增出处必须显式加进白名单并说明理由。
#[test]
fn callback_data_only_via_token() {
    let root = workspace_root();
    let mut files = Vec::new();
    walk_rs(&root.join("crates"), &mut files);
    let allowed = [
        "crates/sousou-bot/src/render/mod.rs",               // `c:<command>`（命令按钮）
        "crates/sousou-bot/src/group_modules.rs",            // `t:<token>`（验证令牌）
        "crates/sousou-bot/src/handlers/action_delivery.rs", // `t:<token>`
        "crates/sousou-bot/src/jobs.rs",                     // `t:<token>`
        "crates/sousou-bot/src/page_view.rs",                // 旧 PageView 兼容（已不再新造）
    ];
    let mut offenders = Vec::new();
    for p in &files {
        let rel = p
            .strip_prefix(&root)
            .unwrap_or(p)
            .to_string_lossy()
            .replace('\\', "/");
        if rel.ends_with("command_contract.rs") || rel.ends_with("architecture_layers.rs") {
            continue;
        }
        let text = std::fs::read_to_string(p).unwrap_or_default();
        for line in code_lines(&text) {
            if line.contains("InlineKeyboardButton::callback(") && !allowed.iter().any(|a| rel == *a) {
                offenders.push(format!("{rel}: {line}"));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "`callback_data` 的新出处没走运行时令牌 / `c:<command>`（§6 约束 14）：\n{}",
        offenders.join("\n")
    );
}

/// §6 约束 15（2026-12-30）：变量模板链不得回归。
///
/// 「命令是主体」之后没有「结果区变量模板」：`VariableDef` / `VariableTemplate` /
/// `OrchestrationCatalog.variables` / `features::variables()` / `editor_dynamic_vars` /
/// `MenuPreviewVar` / `PageView.body_template` 全部退役。
/// 这些都是「流程藏在数据里」的旧形状，回来一个就等于把旧模型又请回来了。
#[test]
fn no_variable_template_regression() {
    let root = workspace_root();
    let mut files = Vec::new();
    walk_rs(&root.join("crates"), &mut files);
    let forbid = [
        "pub struct VariableDef",
        "pub struct VariableTemplate",
        "pub enum VariableTemplateTarget",
        "pub enum VariableInputBinding",
        "pub enum ActionBindingMode",
        "pub fn variables() -> Vec<VariableDef>",
        "pub fn variable_defs()",
        "pub fn editor_dynamic_vars",
        "pub struct MenuPreviewVar",
        "pub struct BodyTemplateMeta",
        "body_template:",
        "variables: Vec<VariableDef>",
    ];
    let mut offenders = Vec::new();
    for p in &files {
        let s = p.to_string_lossy();
        if s.contains("command_contract.rs") || s.contains("architecture_layers.rs") {
            continue;
        }
        let text = std::fs::read_to_string(p).unwrap_or_default();
        for line in code_lines(&text) {
            for needle in forbid {
                if line.contains(needle) {
                    offenders.push(format!("{}: {}", p.display(), line));
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "变量模板链回归（2026-12-30 已退役，§6 约束 15）：\n{}",
        offenders.join("\n")
    );
}

/// §6 约束 17（2026-12-31 补）：`copy_override` 必须真的被运行期消费。
///
/// 之前（S6 迁移后）编排页改覆盖只影响后台显示，真实 Bot 回复是代码默认 ——
/// `list_copy_overrides` 在 `sousou-bot` 里 0 次调用。守卫锁死三个消费点都在：
/// - `flow_runtime.rs`（命令屏幕的 step text / 按钮 label）
/// - `preview.rs`（编排页手机预览）
/// - `bot_launch.rs`（`/` 命令菜单的 description）
#[test]
fn copy_override_has_a_runtime_consumer() {
    let bot_src = workspace_root().join("crates").join("sousou-bot").join("src");
    let read = |rel: &str| {
        std::fs::read_to_string(bot_src.join(rel))
            .unwrap_or_else(|e| panic!("读不到 {rel}: {e}"))
    };
    let runtime = read("handlers/flow_runtime.rs");
    let preview = read("handlers/preview.rs");
    let launch = read("handlers/bot_launch.rs");

    // 三个消费点都必须出现在代码里（不是注释）。
    for (name, text) in [
        ("flow_runtime", &runtime),
        ("preview", &preview),
        ("bot_launch", &launch),
    ] {
        let code = code_lines(text);
        assert!(
            code.iter().any(|l| l.contains("list_copy_overrides") || l.contains("flow_overrides::")),
            "{name} 必须消费 copy_override（否则编排页的覆盖对真实 Bot 无效，§3）"
        );
    }
    // 共用实现（纯函数）在 flow_overrides.rs：step_text / button_label / command_description。
    let helpers = read("handlers/flow_overrides.rs");
    for f in ["fn step_text", "fn button_label", "fn command_description"] {
        assert!(helpers.contains(f), "flow_overrides.rs 缺 `{f}`");
    }
    assert!(
        runtime.contains("flow_overrides::step_text"),
        "屏幕正文必须走 flow_overrides::step_text（覆盖 + 代码默认）"
    );
    assert!(
        runtime.contains("brand.expand"),
        "渲染后的文案必须经 Brand::expand 展开 {{品牌}} 占位符"
    );
}
