//! 原 2 个独立集成测试文件合并为 1 个测试目标（只链接 1 次）。
//! 子模块内容未改动，模块隔离保证同名 helper 不冲突。

#[path = "payments_contract/epusdt_contract.rs"]
mod epusdt_contract;

#[path = "payments_contract/payment_service.rs"]
mod payment_service;
