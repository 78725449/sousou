//! 原 3 个独立集成测试文件合并为 1 个测试目标（只链接 1 次）。
//! 子模块内容未改动，模块隔离保证同名 helper 不冲突。

#[path = "crawler_contract/adapter_health.rs"]
mod adapter_health;

#[path = "crawler_contract/incremental_sync.rs"]
mod incremental_sync;

#[path = "crawler_contract/mtproto_sessions.rs"]
mod mtproto_sessions;

#[path = "crawler_contract/scheduler.rs"]
mod scheduler;
