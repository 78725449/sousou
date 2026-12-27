//! 内部节点索引接口路由（leaf 检索 / lexical 写入与只读统计），body 上限 32 MB。

use axum::{
    routing::{get, post},
    Router,
};

use crate::{indexer, leaf, AdminState};

pub(crate) fn internal_index_routes() -> Router<AdminState> {
    Router::new()
        .route("/api/index/leaf/retrieve", post(leaf::leaf_retrieve))
        .route("/api/index/lexical/upsert", post(indexer::lexical_upsert))
        .route("/api/index/lexical/remove", post(indexer::lexical_remove))
        .route("/api/index/lexical/catalog", get(indexer::lexical_catalog))
        .route("/api/index/lexical/facets", get(indexer::lexical_facets))
        .route("/api/index/lexical/stats", get(indexer::lexical_stats))
        .route("/api/index/lexical/janitor", post(indexer::lexical_janitor))
        .layer(axum::extract::DefaultBodyLimit::max(32 * 1024 * 1024))
}
