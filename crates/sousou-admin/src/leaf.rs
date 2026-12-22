//! B08：远端 leaf 检索接口（供 root 节点 `HttpRemoteLeafClient` 调用）。
//!
//! 只提供本地词法快照的候选召回，不做最终排序 / 广告 / 副作用；
//! 鉴权使用独立的 `SOUSOU_LEAF_TOKEN`（默认回退 `ADMIN_API_TOKEN`）。

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use sousou_core::*;

pub async fn leaf_retrieve(
    State(st): State<crate::AdminState>,
    headers: HeaderMap,
    Json(call): Json<RemoteLeafCall>,
) -> Response {
    let provided = headers
        .get("x-leaf-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !crate::token_matches(provided, &st.config.leaf_api_token) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid or missing x-leaf-token" })),
        )
            .into_response();
    }
    if call.limit == 0 || call.limit > 2000 {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "leaf retrieve limit must be 1..=2000" })),
        )
            .into_response();
    }
    if !call.leaf.index_name.is_empty() && call.leaf.index_name != LEXICAL_INDEX_NAME {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": format!("unsupported leaf index: {}", call.leaf.index_name) })),
        )
            .into_response();
    }

    let catalog = st.engine.lexical.catalog_snapshot();
    if let Some(active) = catalog.as_ref().and_then(|c| c.active_split.as_ref()) {
        if active.generation < call.leaf.generation {
            return (
                StatusCode::CONFLICT,
                Json(json!({
                    "error": "requested split generation is newer than local index",
                    "requested_generation": call.leaf.generation,
                    "local_generation": active.generation,
                })),
            )
                .into_response();
        }
    }

    match st
        .engine
        .retrieve_local_leaf(&call.query, &call.request, call.limit)
        .await
    {
        Ok(hits) => {
            let (split_id, generation) = catalog
                .as_ref()
                .and_then(|c| c.active_split.as_ref())
                .map(|s| (s.split_id.clone(), s.generation))
                .unwrap_or_else(|| (call.leaf.split_id.clone(), call.leaf.generation));
            (
                StatusCode::OK,
                Json(RemoteLeafReply {
                    split_id,
                    generation,
                    hits,
                }),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}