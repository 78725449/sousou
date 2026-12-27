//! 采集管理路由：tgcred 重算、采集账号与角色、采集队列、提交抓取、黑名单。

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sousou_crawler::SnowballTarget;

use crate::{check_admin_token, AdminState};

pub(crate) async fn trigger_tgcred(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    match st.engine.recompute_tgcred_graph().await {
        Ok(updated) => (StatusCode::OK, Json(json!({ "recomputed_peers": updated }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))),
    }
}

pub(crate) async fn list_accounts(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    let list = st.engine.storage.list_crawler_accounts().await.unwrap_or_default();
    (StatusCode::OK, Json(json!(list)))
}

#[derive(Deserialize)]
pub(crate) struct CrawlerAccountRolesReq {
    roles: Vec<String>,
}

pub(crate) async fn set_crawler_account_roles(
    headers: HeaderMap,
    State(st): State<AdminState>,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(body): Json<CrawlerAccountRolesReq>,
) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    let mut normalized: Vec<String> = Vec::new();
    for raw in &body.roles {
        let role = raw.trim().to_ascii_lowercase();
        if role.is_empty() {
            continue;
        }
        let Some(parsed) = sousou_crawler::AccountRole::parse(&role) else {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": format!("unknown account role: {raw}") })),
            );
        };
        let s = parsed.as_str().to_string();
        if !normalized.contains(&s) {
            normalized.push(s);
        }
    }
    if normalized.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "roles cannot be empty" })),
        );
    }
    match st.crawler.mtproto_pool.set_account_roles(&id, &normalized).await {
        Some(account) => (
            StatusCode::OK,
            Json(json!({ "ok": true, "account": account })),
        ),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": format!("crawler account not loaded: {id}") })),
        ),
    }
}
pub(crate) async fn list_queue(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    let list = st.engine.storage.list_submissions(50).await.unwrap_or_default();
    (StatusCode::OK, Json(json!(list)))
}

#[derive(Deserialize)]
pub struct SubmitCrawlReq {
    pub target: String,
    pub crawl_now: Option<bool>,
}

pub(crate) async fn submit_crawl(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(req): Json<SubmitCrawlReq>,
) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    // While crawling is paused an immediate crawl is queued like any other submission.
    if req.crawl_now.unwrap_or(false) && st.config.crawler_enabled {
        match st.crawler.process_target(&req.target).await {
            Ok(indexed) => return (StatusCode::OK, Json(json!({ "mode": "immediate", "indexed": indexed }))),
            Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))),
        }
    }

    let Some(parsed) = SnowballTarget::parse_single(&req.target) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid target format" })));
    };
    let queued = st
        .engine
        .storage
        .enqueue_crawl_task(parsed.to_crawl_task("admin", 95, None))
        .await
        .unwrap_or(false);
    (StatusCode::OK, Json(json!({ "mode": "queued", "enqueued": queued })))
}

#[derive(Deserialize)]
pub struct BlacklistReq {
    pub rule_type: String,
    pub pattern: String,
    pub reason: String,
}

pub(crate) async fn list_blacklist(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    let rules = st.engine.storage.list_blacklist_rules().await.unwrap_or_default();
    (StatusCode::OK, Json(json!(rules)))
}

pub(crate) async fn add_blacklist(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(req): Json<BlacklistReq>,
) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    match st
        .engine
        .storage
        .add_blacklist_rule(&req.rule_type, &req.pattern, &req.reason)
        .await
    {
        Ok(()) => (StatusCode::OK, Json(json!({ "ok": true }))),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))),
    }
}
