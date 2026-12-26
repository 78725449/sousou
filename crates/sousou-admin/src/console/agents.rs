//! 采集节点与 Agent 任务接口：节点心跳、任务租约领取与回写。
//! 从 console.rs 按分布式采集用例纵切。

use super::{ApiError, ApiResult};
use axum::{
    extract::{Path, State},
    http::HeaderMap,
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sousou_core::*;
use crate::AdminState;

// P3: collector nodes, agent tasks
// ----------------------------------------------------------------------------

/// X-8：agent 端点鉴权。这三个端点此前只信请求体里自报的 `node_id`，任何人不带凭据
/// 就能注册节点、领取采集任务、把别的节点的租约回写成「完成」。现在统一要求
/// `x-admin-token`（复用 admin token，不新引 token 类型）。
fn require_agent_admin(
    headers: &HeaderMap,
    st: &AdminState,
) -> std::result::Result<(), ApiError> {
    if crate::token_matches(
        headers
            .get("x-admin-token")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default(),
        &st.config.admin_api_token,
    ) {
        Ok(())
    } else {
        Err(ApiError::new(
            axum::http::StatusCode::UNAUTHORIZED,
            "invalid or missing x-admin-token",
        ))
    }
}

pub(super) async fn list_collector_nodes_admin(State(st): State<AdminState>) -> ApiResult {
    let nodes = st.engine.storage.list_collector_nodes(200).await?;
    Ok(Json(json!({ "nodes": nodes })))
}

#[derive(Deserialize)]
pub struct AgentHeartbeatReq {
    pub node_id: String,
    #[serde(default)]
    pub capabilities: Vec<String>,
}

/// Agent-facing: node heartbeat. X-8: 需要 admin token（见 `require_agent_admin`）。
pub async fn agent_heartbeat(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<AgentHeartbeatReq>,
) -> ApiResult {
    require_agent_admin(&headers, &st)?;
    let node_id = body.node_id.trim();
    if node_id.is_empty() {
        return Err(ApiError::bad_request("node_id is required"));
    }
    let node = st.engine.storage.upsert_collector_node(node_id, &body.capabilities).await?;
    Ok(Json(json!({ "ok": true, "node": node })))
}

#[derive(Deserialize)]
pub struct AgentClaimReq {
    pub node_id: String,
    #[serde(default)]
    pub lease_secs: Option<i64>,
}

/// Agent-facing: claim one crawl task with a lease. X-8: 需要 admin token。
pub async fn agent_claim_task(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<AgentClaimReq>,
) -> ApiResult {
    require_agent_admin(&headers, &st)?;
    let node_id = body.node_id.trim();
    if node_id.is_empty() {
        return Err(ApiError::bad_request("node_id is required"));
    }
    let lease_secs = body.lease_secs.unwrap_or(300).clamp(30, 3600);
    match st.engine.storage.claim_crawl_task_for_node(node_id, lease_secs).await? {
        Some((lease, task)) => Ok(Json(json!({
            "task": {
                "id": lease.task_id,
                "target": task.target,
                "source": task.source,
                "priority": task.priority,
                "attempts": lease.attempts,
                "lease_until": lease.lease_until,
            }
        }))),
        None => Ok(Json(json!({ "task": null }))),
    }
}

#[derive(Deserialize)]
pub struct AgentCompleteReq {
    /// 领取任务的节点 ID（租约围栏：不是当前租约持有者会被拒绝）。
    #[serde(default)]
    pub node_id: String,
    pub state: String,
    #[serde(default)]
    pub reason: Option<String>,
}

/// Agent-facing: report a claimed task's outcome (`resolved`/`failed`/…). X-8: 需要 admin token。
pub async fn agent_complete_task(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<AgentCompleteReq>,
) -> ApiResult {
    require_agent_admin(&headers, &st)?;
    let node_id = body.node_id.trim();
    if node_id.is_empty() {
        return Err(ApiError::bad_request("node_id is required"));
    }
    let state = body.state.trim();
    if state.is_empty() {
        return Err(ApiError::bad_request("state is required"));
    }
    let lease = TaskLease::owned(id, node_id);
    let ok = st
        .engine
        .storage
        .complete_crawl_task_leased(&lease, state, body.reason.as_deref())
        .await?;
    if !ok {
        return Err(ApiError::conflict(format!(
            "crawl task {id} is not held by node {node_id} (lease lost or task finished)"
        )));
    }
    Ok(Json(json!({ "id": id, "node_id": node_id, "state": state })))
}
