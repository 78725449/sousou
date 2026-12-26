//! sousou-server 集成测试（原 11 个独立测试文件合并为 1 个测试目标，只链接 1 次）。
//! 各子模块内容未改动，模块隔离保证同名 helper 不冲突。

#[path = "server_contract/admin_console.rs"]
mod admin_console;

#[path = "server_contract/curation.rs"]
mod curation;

#[path = "server_contract/cursor_pagination.rs"]
mod cursor_pagination;

#[path = "server_contract/integration_search.rs"]
mod integration_search;

#[path = "server_contract/keywords_admin.rs"]
mod keywords_admin;

#[path = "server_contract/multi_node_topology.rs"]
mod multi_node_topology;

#[path = "server_contract/pipeline_golden.rs"]
mod pipeline_golden;

#[path = "server_contract/publish_pipeline.rs"]
mod publish_pipeline;

#[path = "server_contract/remote_indexer.rs"]
mod remote_indexer;

#[path = "server_contract/remote_leaf.rs"]
mod remote_leaf;

#[path = "server_contract/render_preview.rs"]
mod render_preview;
