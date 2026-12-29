//! 启动编排（`start_flow`）的**纯规则**（docs/command-subject-contract.md §5.1）。
//!
//! 规则是数据的规则（welcome 最前唯一 / home 最多一次 / command 必须是
//! `scope=bot` 且非 `admin_only`），所以放在 core，`core_contract` 的守卫 11/16
//! 可以直接测它们。

use super::{CommandSpec, EntryScope, StartStep};

/// 结构规则（§5.1 规则 1、§6 约束 11 前半）：
/// - `welcome` 最多一条且必须在最前；
/// - `home` 最多一次；
/// - `command` 名不能为空。
pub fn validate_start_steps(steps: &[StartStep]) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    let mut welcome_seen = false;
    let mut home_seen = false;
    for (i, step) in steps.iter().enumerate() {
        match step {
            StartStep::Welcome => {
                if welcome_seen {
                    errors.push("start_flow: welcome 只能有一条".into());
                } else if i != 0 {
                    errors.push("start_flow: welcome 必须在最前".into());
                }
                welcome_seen = true;
            }
            StartStep::Home => {
                if home_seen {
                    errors.push("start_flow: home 最多一次".into());
                }
                home_seen = true;
            }
            StartStep::Command { command } => {
                if command.trim().is_empty() {
                    errors.push("start_flow: command 不能为空".into());
                }
            }
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// 引用规则（§5.1 规则 5、§6 约束 11 后半）：`command(N)` 必须存在、`scope = bot`、
/// `admin_only = false`（`/start` 是私聊触发）。
pub fn validate_start_commands(
    steps: &[StartStep],
    commands: &[CommandSpec],
) -> Result<(), Vec<String>> {
    let mut errors = Vec::new();
    for step in steps {
        let StartStep::Command { command } = step else { continue };
        match commands.iter().find(|c| c.name == *command) {
            None => errors.push(format!("start_flow: 命令 `{command}` 不存在")),
            Some(spec) => {
                if spec.scope != EntryScope::Bot {
                    errors.push(format!(
                        "start_flow: 命令 `{command}` 的 scope 是 {:?}，启动是私聊触发，必须 bot",
                        spec.scope
                    ));
                }
                if spec.admin_only {
                    errors.push(format!("start_flow: 命令 `{command}` 是 admin_only，不能由 /start 触发"));
                }
            }
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors) }
}

/// 规则 4 / §6 约束 16：只有**裸 `/start`** 走 `start_flow`；带 payload 的深链
/// （`t.me/bot?start=ref_123`）走各自逻辑，不吃 `start_flow`。
pub fn bare_start_uses_start_flow(deep_link_payload: Option<&str>) -> bool {
    match deep_link_payload {
        None => true,
        Some(p) => p.trim().is_empty(),
    }
}
