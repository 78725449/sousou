//! 原 3 个独立集成测试文件合并为 1 个测试目标（只链接 1 次）。
//! 子模块内容未改动，模块隔离保证同名 helper 不冲突。

#[path = "core_contract/stage0_contracts.rs"]
mod stage0_contracts;

#[path = "core_contract/stage5_governance.rs"]
mod stage5_governance;

#[path = "core_contract/stage9_contract.rs"]
mod stage9_contract;

#[path = "core_contract/architecture_layers.rs"]
mod architecture_layers;

#[path = "core_contract/command_contract.rs"]
mod command_contract;
