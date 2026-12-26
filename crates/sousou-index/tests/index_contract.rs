//! 原 6 个独立集成测试文件合并为 1 个测试目标（只链接 1 次）。
//! 子模块内容未改动，模块隔离保证同名 helper 不冲突。

#[path = "index_contract/analyzer_profile_contract.rs"]
mod analyzer_profile_contract;

#[path = "index_contract/cloud_embedder.rs"]
mod cloud_embedder;

#[path = "index_contract/index_stats_contract.rs"]
mod index_stats_contract;

#[path = "index_contract/port_contract.rs"]
mod port_contract;

#[path = "index_contract/scoring_experiment_contract.rs"]
mod scoring_experiment_contract;

#[path = "index_contract/sharded_split.rs"]
mod sharded_split;
