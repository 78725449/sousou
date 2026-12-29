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
