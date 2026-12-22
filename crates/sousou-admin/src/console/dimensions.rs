//! 数据维度配置模块：分类、分面与快捷筛选。
//! 从 console.rs 按维度配置用例纵切，路由继续由 console::console_routes 挂载。

use super::{audit, ApiError, ApiResult};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sousou_core::*;
use crate::AdminState;

// ----------------------------------------------------------------------------
// Data-driven dimensions (R-15): categories / facets / quick_filters
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
pub struct DimensionQuery {
    pub vertical: Option<String>,
}

fn dimension_vertical(v: Option<&str>) -> Option<&str> {
    v.map(str::trim).filter(|s| !s.is_empty())
}

/// Public read: everything the bot / web / mini-app needs to render facets and tabs.
pub async fn public_dimensions(
    State(st): State<AdminState>,
    Query(q): Query<DimensionQuery>,
) -> ApiResult {
    let vertical = dimension_vertical(q.vertical.as_deref());
    let categories = st.engine.storage.list_categories(vertical).await?;
    let facets = st.engine.storage.list_facets(vertical).await?;
    let quick_filters = st.engine.storage.list_quick_filters(vertical).await?;
    Ok(Json(json!({
        "categories": categories,
        "facets": facets,
        "quick_filters": quick_filters,
    })))
}

pub(super) async fn list_dimensions(State(st): State<AdminState>, Query(q): Query<DimensionQuery>) -> ApiResult {
    public_dimensions(State(st), Query(q)).await
}

pub fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
pub(super) struct CategoryReq {
    slug: String,
    name: String,
    #[serde(default)]
    parent_id: Option<i64>,
    #[serde(default)]
    vertical: String,
    #[serde(default)]
    sort: i32,
    #[serde(default = "default_true")]
    enabled: bool,
}

pub(super) async fn upsert_category(State(st): State<AdminState>, Json(body): Json<CategoryReq>) -> ApiResult {
    let slug = body.slug.trim();
    let name = body.name.trim();
    if slug.is_empty() || name.is_empty() {
        return Err(ApiError::bad_request("slug and name are required"));
    }
    let saved = st
        .engine
        .storage
        .upsert_category(&Category {
            id: 0,
            slug: slug.to_string(),
            name: name.to_string(),
            parent_id: body.parent_id,
            vertical: body.vertical.trim().to_string(),
            sort: body.sort,
            enabled: body.enabled,
        })
        .await?;
    audit(
        &st,
        "dimensions.category.upsert",
        &format!("category:{}", saved.slug),
        json!({ "id": saved.id }),
    )
    .await;
    Ok(Json(json!({ "category": saved })))
}

#[derive(Deserialize)]
pub(super) struct FacetReq {
    vertical: String,
    key: String,
    code: String,
    label: String,
    #[serde(default)]
    sort: i32,
    #[serde(default = "default_true")]
    enabled: bool,
}

pub(super) async fn upsert_facet(State(st): State<AdminState>, Json(body): Json<FacetReq>) -> ApiResult {
    if body.vertical.trim().is_empty()
        || body.key.trim().is_empty()
        || body.code.trim().is_empty()
        || body.label.trim().is_empty()
    {
        return Err(ApiError::bad_request("vertical, key, code and label are required"));
    }
    let saved = st
        .engine
        .storage
        .upsert_facet(&Facet {
            id: 0,
            vertical: body.vertical.trim().to_string(),
            key: body.key.trim().to_string(),
            code: body.code.trim().to_string(),
            label: body.label.trim().to_string(),
            sort: body.sort,
            enabled: body.enabled,
        })
        .await?;
    audit(
        &st,
        "dimensions.facet.upsert",
        &format!("facet:{}:{}:{}", saved.vertical, saved.key, saved.code),
        json!({ "id": saved.id }),
    )
    .await;
    Ok(Json(json!({ "facet": saved })))
}

fn default_facet_key() -> String {
    "video".to_string()
}

#[derive(Deserialize)]
pub(super) struct QuickFilterReq {
    #[serde(default)]
    vertical: String,
    #[serde(default = "default_facet_key")]
    facet_key: String,
    code: String,
    label: String,
    #[serde(default)]
    sort: i32,
    #[serde(default = "default_true")]
    enabled: bool,
}

pub(super) async fn upsert_quick_filter(State(st): State<AdminState>, Json(body): Json<QuickFilterReq>) -> ApiResult {
    if body.code.trim().is_empty() || body.label.trim().is_empty() {
        return Err(ApiError::bad_request("code and label are required"));
    }
    let vertical = if body.vertical.trim().is_empty() {
        "video".to_string()
    } else {
        body.vertical.trim().to_string()
    };
    let saved = st
        .engine
        .storage
        .upsert_quick_filter(&QuickFilter {
            id: 0,
            vertical,
            facet_key: body.facet_key.trim().to_string(),
            code: body.code.trim().to_string(),
            label: body.label.trim().to_string(),
            sort: body.sort,
            enabled: body.enabled,
        })
        .await?;
    audit(
        &st,
        "dimensions.quick_filter.upsert",
        &format!("quick_filter:{}:{}:{}", saved.vertical, saved.facet_key, saved.code),
        json!({ "id": saved.id }),
    )
    .await;
    Ok(Json(json!({ "quick_filter": saved })))
}
