//! `sousou-bot` 唯一测试目标（docs/code-quality-standard.md §3.8）。
//!
//! 跨模块 / 跨后端的断言放这里；单测留在被测文件底部的 `#[cfg(test)] mod tests`。

#[path = "sousou_bot_contract/command_flow_foundation.rs"]
mod command_flow_foundation;

#[path = "sousou_bot_contract/command_flow_start_flow.rs"]
mod command_flow_start_flow;

#[path = "sousou_bot_contract/command_flow_help.rs"]
mod command_flow_help;

#[path = "sousou_bot_contract/command_flow_report.rs"]
mod command_flow_report;

#[path = "sousou_bot_contract/command_flow_ads_order.rs"]
mod command_flow_ads_order;

#[path = "sousou_bot_contract/command_flow_bulk.rs"]
mod command_flow_bulk;

#[path = "sousou_bot_contract/command_flow_inputs.rs"]
mod command_flow_inputs;
