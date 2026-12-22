//! 统一标注层后台模块：查询、人工修正与版本化重打。
//! 从 console.rs 按标注用例纵切，路由继续由 console::console_routes 挂载。

use super::{audit, ApiError, ApiResult};
use axum::{
    extract::{Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use crate::AdminState;

// ---------------------------------------------------------------------------
// 统一标注层（Annotation Layer，P0-0）：查询 / 人工修正 / 版本重打
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct AdminAnnotationReq {
    pub subject_type: String,
    pub subject_id: String,
    pub key: String,
    pub value: Value,
    #[serde(default)]
    pub evidence: Option<Value>,
}

/// GET /api/admin/annotations?subject_type=peer&subject_id=-100123：某主体当前 active 标注。
pub(super) async fn admin_list_annotations(
    State(st): State<AdminState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let subject_type = q.get("subject_type").map(String::as_str).unwrap_or("").trim();
    let subject_id = q.get("subject_id").map(String::as_str).unwrap_or("").trim();
    if subject_type.is_empty() || subject_id.is_empty() {
        return Err(ApiError::bad_request("subject_type and subject_id are required"));
    }
    let annotations = st.engine.storage.list_annotations(subject_type, subject_id).await?;
    Ok(Json(json!({
        "subject_type": subject_type,
        "subject_id": subject_id,
        "annotations": annotations,
    })))
}

/// POST /api/admin/annotations：人工新增/覆盖标注（source=human；不可人工改或硬红线 key 拒绝）。
pub(super) async fn admin_upsert_annotation(
    State(st): State<AdminState>,
    Json(body): Json<AdminAnnotationReq>,
) -> ApiResult {
    let Some(subject_type) = sousou_core::SubjectType::from_str(&body.subject_type) else {
        return Err(ApiError::bad_request("subject_type must be content|peer"));
    };
    let subject_id = body.subject_id.trim();
    if subject_id.is_empty() {
        return Err(ApiError::bad_request("subject_id is required"));
    }
    let key = body.key.trim();
    let Some(spec) = sousou_core::taxonomy_key(key) else {
        return Err(ApiError::bad_request(format!("unknown annotation key: {key}")));
    };
    if spec.hard_redline {
        return Err(ApiError::bad_request(format!(
            "annotation {key} is a hard redline and cannot be edited"
        )));
    }
    if !spec.human_editable || !spec.allowed_sources.contains(&sousou_core::AnnotationSource::Human) {
        return Err(ApiError::bad_request(format!("annotation {key} is not human-editable")));
    }
    let value: sousou_core::AnnotationValue = serde_json::from_value(body.value)
        .map_err(|_| ApiError::bad_request("value must be bool, number, string or string[]"))?;
    let kind_ok = matches!(
        (spec.value_kind, &value),
        ("bool", sousou_core::AnnotationValue::Bool(_))
            | ("number", sousou_core::AnnotationValue::Number(_))
            | ("text", sousou_core::AnnotationValue::Text(_))
            | ("tags", sousou_core::AnnotationValue::Tags(_))
    );
    if !kind_ok {
        return Err(ApiError::bad_request(format!("annotation {key} expects {}", spec.value_kind)));
    }
    let ann = sousou_core::Annotation::new(
        subject_type,
        subject_id,
        key,
        value,
        sousou_core::AnnotationSource::Human,
    )
    .with_version("admin_console")
    .with_evidence(body.evidence.unwrap_or_else(|| json!({ "rule": "admin_console" })));
    let written = st.engine.storage.upsert_annotations(&[ann]).await?;
    if subject_type == sousou_core::SubjectType::Content {
        if let Err(e) = st.engine.refresh_document_projection(subject_id).await {
            tracing::warn!("refresh document projection failed for {subject_id}: {e}");
        }
    }
    audit(
        &st,
        "annotation.upsert",
        "annotations",
        json!({ "subject_type": subject_type.as_str(), "subject_id": subject_id, "key": key, "written": written }),
    )
    .await;
    let annotations = st.engine.storage.list_annotations(subject_type.as_str(), subject_id).await?;
    Ok(Json(json!({ "ok": true, "written": written, "annotations": annotations })))
}

#[derive(Deserialize, Default)]
pub(super) struct AdminReannotateReq {
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub doc_id: Option<String>,
}

/// POST /api/admin/annotations/reannotate：按当前规则版本重打内容标注（幂等，未变化不写）。
async fn reannotate_one_document(
    st: &AdminState,
    doc: &sousou_core::IndexedDocument,
) -> std::result::Result<(usize, usize), ApiError> {
    let existing = st
        .engine
        .storage
        .list_annotations("content", &doc.doc_id)
        .await?;
    let generated = sousou_algo::annotate_document(doc, false);
    let keep: Vec<String> = generated.iter().map(|a| a.key.clone()).collect();
    // 只写需要变化的规则标注：人工等更高优先级 active 不覆盖；同来源同版本同内容跳过。
    let fresh: Vec<sousou_core::Annotation> = generated
        .into_iter()
        .filter(|a| {
            !existing.iter().any(|e| {
                e.key == a.key
                    && (e.source.priority() > a.source.priority()
                        || (e.source == a.source
                            && e.source_version == a.source_version
                            && e.value == a.value
                            && e.evidence == a.evidence))
            })
        })
        .collect();
    let written = if fresh.is_empty() {
        0
    } else {
        st.engine.storage.upsert_annotations(&fresh).await?
    };
    let retired = st
        .engine
        .storage
        .retire_annotations_except(
            "content",
            &doc.doc_id,
            sousou_core::AnnotationSource::Rule,
            &keep,
        )
        .await?;
    if written > 0 || retired > 0 {
        if let Err(e) = st.engine.refresh_document_projection(&doc.doc_id).await {
            tracing::warn!("refresh projection failed after reannotate {}: {e}", doc.doc_id);
        }
    }
    Ok((written, retired))
}

pub(super) async fn admin_reannotate_annotations(
    State(st): State<AdminState>,
    Json(body): Json<AdminReannotateReq>,
) -> ApiResult {
    let mut scanned = 0usize;
    let mut written = 0usize;
    let mut retired = 0usize;
    let mut sample_doc_id: Option<String> = body.doc_id.clone();
    if let Some(doc_id) = body.doc_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(doc) = st.engine.storage.get_document(doc_id).await? {
            scanned = 1;
            let (w, r) = reannotate_one_document(&st, &doc).await?;
            written += w;
            retired += r;
        }
    } else {
        let limit = body.limit.unwrap_or(500).clamp(1, 5000);
        let docs = st.engine.storage.list_documents_admin(&[], limit, 0).await?;
        for doc in &docs {
            scanned += 1;
            let (w, r) = reannotate_one_document(&st, doc).await?;
            written += w;
            retired += r;
        }
        sample_doc_id = docs.first().map(|d| d.doc_id.clone());
    }
    audit(
        &st,
        "annotation.reannotate",
        "annotations",
        json!({ "scanned": scanned, "written": written, "retired": retired, "doc_id": sample_doc_id }),
    )
    .await;
    Ok(Json(json!({
        "ok": true,
        "scanned": scanned,
        "written": written,
        "retired": retired,
        "sample_doc_id": sample_doc_id,
    })))
}
