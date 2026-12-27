//! 观测与运维路由：健康检查、公开指标、排名权重读写（含权重合法性校验）。

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde_json::json;
use sousou_core::*;
use tracing::info;

use crate::{check_admin_token, AdminState};

/// Rejects weights that would break ranking (NaN, negative, absurd magnitudes).
pub(crate) fn validate_weights(w: &RankingWeights) -> std::result::Result<(), String> {
    let floats = [
        ("bm25_weight", w.bm25_weight),
        ("vector_weight", w.vector_weight),
        ("tgcred_weight", w.tgcred_weight),
        ("video_quality_weight", w.video_quality_weight),
        ("engagement_weight", w.engagement_weight),
        ("quality_weight", w.quality_weight),
        ("adult_interest_weight", w.adult_interest_weight),
        ("freshness_weight", w.freshness_weight),
        ("bayesian_ctr_weight", w.bayesian_ctr_weight),
        ("user_affinity_weight", w.user_affinity_weight),
        ("media_code_exact_boost", w.media_code_exact_boost),
        ("bait_clip_penalty", w.bait_clip_penalty),
        ("impersonation_scam_penalty", w.impersonation_scam_penalty),
    ];
    for (name, v) in floats {
        if !v.is_finite() || !(0.0..=5.0).contains(&v) {
            return Err(format!("{name} must be within 0..=5"));
        }
    }
    if !(0.0..=1.0).contains(&w.min_relative_bm25) || !(0.0..=1.0).contains(&w.min_vector_similarity) {
        return Err("relevance thresholds must be within 0..=1".into());
    }
    if w.simhash_hamming_threshold > 64 {
        return Err("simhash_hamming_threshold must be <= 64".into());
    }
    if !(1..=20).contains(&w.max_per_peer_per_page) {
        return Err("max_per_peer_per_page must be within 1..=20".into());
    }
    if !w.freshness_half_life_hours.is_finite() || w.freshness_half_life_hours <= 0.0 {
        return Err("freshness_half_life_hours must be positive".into());
    }
    Ok(())
}

/// 真实健康检查：探一次存储可用性（`get_metrics`），存储不可用时返回 503。
///
/// 此前这里是写死的 `{"status":"ok"}`，后台「服务状态」是一条假绿灯 —— 存储/DB 挂了
/// 仍然显示正常。现在失败分支回 503 + `status: "error"`，前端 `api()` 会抛 ApiError，
/// `renderSystemSettings` 里的 `.catch(() => ({ status: 'error' }))` 兜底成 ⚠️ 异常。
/// `service` 字段名与取值保持不变（外部部署脚本/文档依赖）。
pub(crate) async fn health_check(State(st): State<AdminState>) -> (StatusCode, Json<serde_json::Value>) {
    match st.engine.storage.get_metrics().await {
        Ok(m) => (
            StatusCode::OK,
            Json(json!({
                "status": "ok",
                "service": "sousou-hybrid-search",
                "documents": m.total_documents,
            })),
        ),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "error",
                "service": "sousou-hybrid-search",
                "error": e.to_string(),
            })),
        ),
    }
}

/// 公开指标只暴露健康状态，不暴露原始错误、节点名或探针归属（这些只在受保护的管理端可见）。
pub(crate) fn redact_adapter_health_for_public(metrics: &mut serde_json::Value) {
    let Some(rows) = metrics.get_mut("adapter_health").and_then(|v| v.as_array_mut()) else {
        return;
    };
    for row in rows {
        let Some(obj) = row.as_object_mut() else { continue };
        let had_error = obj
            .get("last_error")
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty());
        obj.remove("last_error");
        obj.remove("last_node");
        obj.remove("probe_owner");
        obj.insert("last_error_present".to_string(), json!(had_error));
    }
}

pub(crate) async fn get_metrics(State(st): State<AdminState>) -> impl IntoResponse {
    match st.engine.storage.get_metrics().await {
        Ok(m) => {
            let mut body = serde_json::to_value(&m).unwrap_or_else(|_| json!({}));
            redact_adapter_health_for_public(&mut body);
            body["index_catalog"] = json!(st.engine.catalog_persist_stats().await);
            body["search_runtime"] = json!(st.engine.search_runtime_metrics());
            body["discovery_runtime"] = json!(sousou_core::discovery_runtime_metrics());
            (StatusCode::OK, Json(body))
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() }))),
    }
}

/// X-5: reading the ranking weights is admin-only, exactly like writing them.
pub(crate) async fn get_weights(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    let w = st.engine.weights.read().clone();
    // 错误分支是 Json<Value>（check_admin_token 的返回类型），这里统一成 Value，
    // 保证 `impl IntoResponse` 两条路径同型。
    (StatusCode::OK, Json(json!(w)))
}

pub(crate) async fn update_weights(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(new_weights): Json<RankingWeights>,
) -> impl IntoResponse {
    if let Err(resp) = check_admin_token(&headers, &st.config.admin_api_token) {
        return resp;
    }
    if let Err(msg) = validate_weights(&new_weights) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": msg })));
    }
    if let Err(e) = st.engine.update_weights(new_weights.clone()).await {
        return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": e.to_string() })));
    }
    let _ = st
        .engine
        .storage
        .append_audit_log("weights.update", "ranking_weights", &json!(new_weights))
        .await;
    info!("Hot-reloaded and persisted RankingWeights via Admin API");
    (StatusCode::OK, Json(json!({ "updated": true, "persisted": true, "weights": new_weights })))
}
