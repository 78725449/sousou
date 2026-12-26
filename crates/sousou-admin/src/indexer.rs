//! B09：远端 lexical indexer 写接口（供 root/crawler 节点 `HttpRemoteLexicalIndex` 调用）。
//!
//! 只负责把文档/删除落到本节点 Tantivy 并同步共享 catalog；搜索排序、广告、副作用仍由 root 负责。
//! 鉴权复用内部节点 token（`x-leaf-token`，`SOUSOU_LEAF_TOKEN`；不回退 `ADMIN_API_TOKEN`，未设置即 fail-closed）。

use axum::{
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use sousou_core::*;
use std::collections::HashMap;

fn unauthorized() -> Response {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": "invalid or missing x-leaf-token" })),
    )
        .into_response()
}

fn authorize(st: &crate::AdminState, headers: &HeaderMap) -> Option<Response> {
    if crate::leaf_token_ok(headers, &st.config.leaf_api_token) {
        None
    } else {
        Some(unauthorized())
    }
}

pub async fn lexical_upsert(
    State(st): State<crate::AdminState>,
    headers: HeaderMap,
    Json(req): Json<RemoteIndexerUpsertRequest>,
) -> Response {
    if let Some(resp) = authorize(&st, &headers) {
        return resp;
    }
    if req.projected && req.projections.len() != req.docs.len() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "projected upsert requires matching docs/projections lengths" })),
        )
            .into_response();
    }
    let result = if req.projected {
        let pairs: Vec<(&IndexedDocument, &DocumentProjection)> =
            req.docs.iter().zip(req.projections.iter()).collect();
        st.engine.lexical.upsert_documents_projected(&pairs).await
    } else {
        st.engine.lexical.upsert_documents(&req.docs).await
    };
    match result {
        Ok(receipt) => {
            if let Err(e) = st.engine.sync_shared_catalog_now().await {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("catalog sync failed after upsert: {e}") })),
                )
                    .into_response();
            }
            (StatusCode::OK, Json(RemoteIndexerReply { receipt })).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

pub async fn lexical_remove(
    State(st): State<crate::AdminState>,
    headers: HeaderMap,
    Json(req): Json<RemoteIndexerRemoveRequest>,
) -> Response {
    if let Some(resp) = authorize(&st, &headers) {
        return resp;
    }
    match st.engine.lexical.remove_documents(&req.doc_ids).await {
        Ok(()) => {
            if let Err(e) = st.engine.sync_shared_catalog_now().await {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("catalog sync failed after remove: {e}") })),
                )
                    .into_response();
            }
            (
                StatusCode::OK,
                Json(json!({ "removed": req.doc_ids.len() })),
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

pub async fn lexical_catalog(
    State(st): State<crate::AdminState>,
    headers: HeaderMap,
) -> Response {
    if let Some(resp) = authorize(&st, &headers) {
        return resp;
    }
    let catalog = st.engine.lexical.catalog_snapshot().await;
    (StatusCode::OK, Json(catalog)).into_response()
}

pub async fn lexical_facets(
    State(st): State<crate::AdminState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(resp) = authorize(&st, &headers) {
        return resp;
    }
    let field = q.get("field").map(String::as_str).unwrap_or("category");
    if !crate::INDEX_FACET_FIELDS.contains(&field) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({
                "error": format!(
                    "unsupported facet field; expected one of {}",
                    crate::INDEX_FACET_FIELDS.join(", ")
                )
            })),
        )
            .into_response();
    }
    match st.engine.lexical.facet_counts(field).await {
        Ok(counts) => (
            StatusCode::OK,
            Json(RemoteFacetReply {
                field: field.to_string(),
                counts,
            }),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

pub async fn lexical_stats(
    State(st): State<crate::AdminState>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    if let Some(resp) = authorize(&st, &headers) {
        return resp;
    }
    let peer_ids = match q.get("peer_ids").map(|raw| raw.trim()) {
        None => None,
        Some("") => Some(Vec::new()),
        Some(raw) => {
            let mut ids = Vec::new();
            for part in raw.split(',') {
                match part.trim().parse::<i64>() {
                    Ok(id) => ids.push(id),
                    Err(_) => {
                        return (
                            StatusCode::BAD_REQUEST,
                            Json(json!({
                                "error": "invalid peer_ids; expected comma-separated integers"
                            })),
                        )
                            .into_response();
                    }
                }
            }
            Some(ids)
        }
    };
    match st.engine.lexical.peer_index_stats(peer_ids.as_deref()).await {
        Ok(stats) => (StatusCode::OK, Json(stats)).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

pub async fn lexical_janitor(
    State(st): State<crate::AdminState>,
    headers: HeaderMap,
    Json(policy): Json<RetentionPolicy>,
) -> Response {
    if let Some(resp) = authorize(&st, &headers) {
        return resp;
    }
    match st.engine.lexical.run_janitor(&policy).await {
        Ok(report) => {
            if let Err(e) = st.engine.sync_shared_catalog_now().await {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({ "error": format!("catalog sync failed after janitor: {e}") })),
                )
                    .into_response();
            }
            (StatusCode::OK, Json(report)).into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}
