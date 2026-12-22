//! 关键词定向模块：关键词目标与付费/排序权重配置。
//! 从 console.rs 按关键词定向用例纵切，路由继续由 console::console_routes 挂载。

use super::{audit, default_true, ApiError, ApiResult};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::json;
use crate::AdminState;

// ----------------------------------------------------------------------------
// Keyword targeting (R-20..R-22): keywords + keyword_targets (paid / sort weights)
// ----------------------------------------------------------------------------

pub(super) async fn list_target_keywords(State(st): State<AdminState>) -> ApiResult {
    let keywords = st.engine.storage.list_keywords(200).await?;
    Ok(Json(json!({ "keywords": keywords })))
}

#[derive(Deserialize)]
pub(super) struct TargetKeywordReq {
    title: String,
    #[serde(default)]
    money_cents: i64,
    #[serde(default = "default_true")]
    enabled: bool,
}

pub(super) async fn upsert_target_keyword(State(st): State<AdminState>, Json(body): Json<TargetKeywordReq>) -> ApiResult {
    let title = body.title.trim();
    if title.is_empty() {
        return Err(ApiError::bad_request("title is required"));
    }
    let saved = st.engine.storage.upsert_keyword(title, body.money_cents, body.enabled).await?;
    audit(&st, "keyword.target.upsert", &format!("keyword:{}", saved.id), json!({ "title": saved.title })).await;
    Ok(Json(json!({ "keyword": saved })))
}

#[derive(Deserialize)]
pub(super) struct KeywordTargetQuery {
    pub keyword: Option<String>,
}

pub(super) async fn list_keyword_targets_admin(
    State(st): State<AdminState>,
    Query(q): Query<KeywordTargetQuery>,
) -> ApiResult {
    let Some(keyword) = q.keyword.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(ApiError::bad_request("keyword query parameter is required"));
    };
    let targets = st.engine.storage.list_keyword_targets(keyword).await?;
    Ok(Json(json!({ "keyword": keyword, "targets": targets })))
}

#[derive(Deserialize)]
pub(super) struct KeywordTargetReq {
    #[serde(default)]
    keyword_id: Option<i64>,
    #[serde(default)]
    keyword: Option<String>,
    peer_id: i64,
    #[serde(default)]
    sort: i32,
    #[serde(default)]
    paid_until: Option<chrono::DateTime<chrono::Utc>>,
}

pub(super) async fn upsert_keyword_target_admin(
    State(st): State<AdminState>,
    Json(body): Json<KeywordTargetReq>,
) -> ApiResult {
    let keyword_id = if let Some(id) = body.keyword_id {
        id
    } else if let Some(title) = body.keyword.as_deref() {
        st.engine
            .storage
            .find_keyword(title.trim())
            .await?
            .map(|k| k.id)
            .ok_or_else(|| ApiError::not_found("keyword"))?
    } else {
        return Err(ApiError::bad_request("keyword_id or keyword is required"));
    };
    let saved = st
        .engine
        .storage
        .upsert_keyword_target(keyword_id, body.peer_id, body.sort, body.paid_until)
        .await?;
    audit(
        &st,
        "keyword.target.target.upsert",
        &format!("keyword_target:{}", saved.id),
        json!({ "keyword_id": saved.keyword_id, "peer_id": saved.peer_id, "sort": saved.sort }),
    )
    .await;
    Ok(Json(json!({ "target": saved })))
}

pub(super) async fn delete_keyword_target_admin(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
) -> ApiResult {
    let deleted = st.engine.storage.delete_keyword_target(id).await?;
    if !deleted {
        return Err(ApiError::not_found(format!("keyword target {id}")));
    }
    audit(&st, "keyword.target.target.delete", &format!("keyword_target:{id}"), json!({})).await;
    Ok(Json(json!({ "deleted": true })))
}
