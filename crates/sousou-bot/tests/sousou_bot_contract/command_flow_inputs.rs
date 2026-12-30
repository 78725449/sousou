//! flow 的 `Call` 步所调动作的**必填输入**必须有来源（2026-12-30 补）。
//!
//! `merged_inputs` 的约定：Ask/Choose 的答案按 **step id = 动作输入字段名** 摊平
//! 送进 `Call`。若 step id 和字段名对不上（`ask_target` vs `target`），动作永远
//! 拿不到值 —— 这类漂移没有编译错误，只能靠守卫。
//!
//! 允许的另外两条来源：
//! - `command_args`：斜杠命令后的参数原文（`/warn 123`、`/s 关键词`），
//!   动作源码里读 `input.str("command_args")` 时算有来源；
//! - 可选字段（`required == false`）不要求。
//!
//! 不启动 bot、不连 Telegram。

use sousou_bot::commands::registry;
use sousou_core::flow::FlowStep;

/// 动作源码里是否读 `command_args`（斜杠参数那一路）。
fn action_reads_command_args(action_id: &str) -> bool {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = root.join("src").join("features");
    let mut files = Vec::new();
    collect_rs(&src, &mut files);
    let needle = format!("\"{action_id}\"");
    for f in files {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        // 该动作的 handler 在同文件里读 `command_args` → 认为有来源。
        if text.contains(&needle) && text.contains("command_args") {
            return true;
        }
    }
    false
}

fn collect_rs(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_rs(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// 每条 flow 的 `Call` 步所调动作的 required 输入，必须被 Ask/Choose 步
/// （字段名 = step id）或 `command_args` 接住。
#[test]
fn call_action_required_inputs_are_reachable_from_flow_steps() {
    let e = registry::engine().expect("flow 注册表可构建");
    let actions = sousou_bot::compose::registry();
    let mut missing = Vec::new();
    for cmd in e.commands() {
        let Some(flow) = e.flow_for_command(&cmd.name) else { continue };
        let step_ids: Vec<&str> = flow.steps.iter().map(|s| s.id()).collect();
        for step in &flow.steps {
            let FlowStep::Call(call) = step else { continue };
            let Some(entry) = actions.get(&call.action) else {
                missing.push(format!("{} → {}：动作未注册", cmd.name, call.action));
                continue;
            };
            let reads_args = action_reads_command_args(&call.action);
            for f in &entry.def.input.fields {
                if !f.required {
                    continue;
                }
                if step_ids.contains(&f.key.as_str()) {
                    continue;
                }
                // 动作自己读 `input.str("command_args")` → 斜杠命令的参数原文就是它的来源
                // （`/s 关键词` 的 `keyword`、`/warn 123` 的 `target`）。
                if reads_args {
                    continue;
                }
                missing.push(format!(
                    "{} → {}：required 输入 `{}` 没有对应 step（Ask/Choose 的 step id 必须 = 字段名）",
                    cmd.name, call.action, f.key
                ));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "flow 的 Call 动作必填输入没有来源（动作永远拿不到值）：\n{}",
        missing.join("\n")
    );
}
