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

/// 新模型的命令注册表（代码真源）。
fn registry_path() -> PathBuf {
    workspace_root()
        .join("crates")
        .join("sousou-bot")
        .join("src")
        .join("commands")
        .join("registry.rs")
}

/// 抽出 `pub fn <name>()` 的函数体（从签名到下一个顶层 `pub fn` 或 EOF）。
fn fn_body<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let marker = format!("pub fn {name}(");
    let start = text.find(&marker)?;
    let rest = &text[start..];
    let end = rest[1..]
        .find("\npub fn ")
        .map(|i| i + 1)
        .unwrap_or(rest.len());
    Some(&rest[..end])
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

/// §6 约束 5：每条命令必须有一个 `flow`，且该 flow 必须在流程注册表里（悬空即 fail）。
///
/// 地基阶段注册表为空 → 空集通过；一旦加第一条命令，这条守卫立刻开始卡。
#[test]
fn every_command_has_a_flow() {
    let path = registry_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        // 注册表文件还没建（地基之前）→ 不误报；建了之后就必须过。
        return;
    };

    let commands = fn_body(&text, "commands").expect("registry.rs 必须有 pub fn commands()");
    let flows = fn_body(&text, "flows").expect("registry.rs 必须有 pub fn flows()");

    let declared: std::collections::BTreeSet<String> = literals(flows, "id").into_iter().collect();
    let referenced = literals(commands, "flow");

    let mut violations = Vec::new();
    for flow in &referenced {
        if !declared.contains(flow) {
            violations.push(flow.clone());
        }
    }
    assert!(
        violations.is_empty(),
        "这些命令的 `flow` 在 flows() 里查不到（§6 约束 5：命令必须有一个 flow、不得悬空）：{violations:?}"
    );

    // 命令必须有 `name`（`CommandSpec.name` 是路由键，空 = 悬空命令）。
    let names = literals(commands, "name");
    assert!(
        !names.iter().any(|n| n.trim().is_empty()),
        "commands() 里存在空 `name` 的命令"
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
    use sousou_core::flow::{CommandSpec, FlowScope, StartStep};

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
        scope: FlowScope::Bot,
        admin_only: false,
        description: "x".into(),
        flow: "rank.flow".into(),
    };
    let steps = vec![StartStep::Command { command: "rank".into() }];
    assert!(validate_start_commands(&steps, &[bot.clone()]).is_ok());

    let mut group = bot.clone();
    group.name = "warn".into();
    group.scope = FlowScope::Group;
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
