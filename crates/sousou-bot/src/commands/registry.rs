//! 新命令注册表（「命令是主体」）：命令 / 流程 / 默认话术的**唯一代码真源**。
//!
//! 地基阶段（§11 步骤 1）：**空注册表**——一条命令都还没加。
//! 后续按 §11 步骤 3 起「一条一条加」：每加一条命令 = 一个目录 + 本表一行。
//!
//! ⚠️ 旧 `commands/mod.rs` 的 `EntrypointSpec` 注册表仍描述现状（阶段 6 才切主入口），
//! 本文件是**新模型**的注册表，两者并存到切换那一步。

use std::collections::BTreeMap;

use crate::flows::engine::FlowEngine;
use crate::flows::{CommandCopy, CommandSpec, FlowDef};

/// 新模型的命令声明（§1 ②）。§11 步骤 3 起一条一条加。
pub fn commands() -> Vec<CommandSpec> {
    let mut out = vec![
        crate::commands::help::command(),
        crate::commands::report::command(),
        crate::commands::ads_order::command(),
    ];
    out.extend(crate::commands::group_moderation::commands());
    out.extend(crate::commands::group_member::commands());
    out.extend(crate::commands::bot_misc::commands());
    out.extend(crate::commands::bot_pages::commands());
    out.push(crate::commands::withdraw::command());
    out.push(crate::commands::clone::command());
    out
}

/// 新模型的流程骨架（§1 ③）。
pub fn flows() -> Vec<FlowDef> {
    let mut out = vec![
        crate::commands::help::flow(),
        crate::commands::report::flow(),
        crate::commands::ads_order::flow(),
    ];
    out.extend(crate::commands::group_moderation::flows());
    out.extend(crate::commands::group_member::flows());
    out.extend(crate::commands::bot_misc::flows());
    out.extend(crate::commands::bot_pages::flows());
    out.push(crate::commands::withdraw::flow());
    out.push(crate::commands::clone::flow());
    out
}

/// 新模型的话术默认值（§3）。
pub fn copies() -> BTreeMap<String, CommandCopy> {
    let mut out = BTreeMap::new();
    // 话术 key 统一 `scope:name`（同 name 不同 scope 不冲突）。
    out.insert("bot:help".to_string(), crate::commands::help::copy());
    out.insert("bot:report".to_string(), crate::commands::report::copy());
    out.insert("bot:adsorder".to_string(), crate::commands::ads_order::copy());
    out.extend(crate::commands::group_moderation::copies());
    out.extend(crate::commands::group_member::copies());
    out.extend(crate::commands::bot_misc::copies());
    out.extend(crate::commands::bot_pages::copies());
    out.insert("bot:withdraw".to_string(), crate::commands::withdraw::copy());
    out.insert("bot:clone".to_string(), crate::commands::clone::copy());
    out
}

/// 从三张代码表构建引擎（命令 → 流程 → 话术）。
///
/// 空注册表也必须能构建（§11 步骤 1 验收：注册表为空也能启动）。
pub fn engine() -> Result<FlowEngine, String> {
    FlowEngine::new(commands(), flows(), copies())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sousou_core::flow::StartStep;

    #[test]
    fn registry_builds_with_all_commands() {
        let e = engine().expect("注册表必须能构建");
        // 26 条旧命令 + S3 withdraw + S6 clone（深链落点）= 28。
        // 注意同名不同 scope 的：config（群+频道）、cancel（私聊+群）各算两条。
        assert_eq!(e.commands().count(), 28);
        assert!(e.first_outcome("help").is_some());
        assert!(e.first_outcome("report").is_some());
        assert!(e.first_outcome("adsorder").is_some());
        // 同名不同 scope：两条都注册、且 scope 分开查。
        assert!(e
            .command_in_scope(sousou_core::flow::EntryScope::Group, "config")
            .is_some());
        assert!(e
            .command_in_scope(sousou_core::flow::EntryScope::Channel, "config")
            .is_some());
        assert!(e
            .command_in_scope(sousou_core::flow::EntryScope::Group, "cancel")
            .is_some());
        assert!(e
            .command_in_scope(sousou_core::flow::EntryScope::Bot, "cancel")
            .is_some());
    }

    #[test]
    fn start_flow_welcome_runs_on_an_empty_registry() {
        // §11 步骤 2 的验收：`[welcome]` 能跑（占位：不依赖任何命令）。
        let plan = crate::entry::StartPlan::from_steps(vec![StartStep::Welcome]).unwrap();
        assert!(plan.has_welcome());
        assert!(plan.commands().is_empty());
    }
}
