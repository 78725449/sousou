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

/// 新模型的命令声明（§1 ②）。**空** = 地基阶段。
pub fn commands() -> Vec<CommandSpec> {
    vec![]
}

/// 新模型的流程骨架（§1 ③）。**空** = 地基阶段。
pub fn flows() -> Vec<FlowDef> {
    vec![]
}

/// 新模型的话术默认值（§3）。**空** = 地基阶段。
pub fn copies() -> BTreeMap<String, CommandCopy> {
    BTreeMap::new()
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
    fn empty_registry_builds_and_has_no_commands() {
        let e = engine().expect("空注册表必须能构建（§11 步骤 1）");
        assert_eq!(e.commands().count(), 0);
        assert_eq!(e.first_outcome("help"), None);
    }

    #[test]
    fn start_flow_welcome_runs_on_an_empty_registry() {
        // §11 步骤 2 的验收：`[welcome]` 能跑（占位：不依赖任何命令）。
        let plan = crate::entry::StartPlan::from_steps(vec![StartStep::Welcome]).unwrap();
        assert!(plan.has_welcome());
        assert!(plan.commands().is_empty());
    }
}
