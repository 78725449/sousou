//! 命令作用域（`EntryScope`）：命令/流程的适用面。
//!
//! 旧「命令入口表」(`EntrypointSpec` / `EntryTarget` / `CommandKind`) 已退役（2026-12-30）：
//! 命令表是 `commands/registry.rs` 的 flow 注册表，没有第二张入口表。
//! 只剩 `EntryScope`——`flow::CommandSpec.scope` 与 `start_flow` 合法性校验要用它。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryScope {
    Bot,
    Channel,
    Group,
}
