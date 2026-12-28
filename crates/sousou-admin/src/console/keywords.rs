//! 关键词运营与内容治理模块：禁用词、命中测试、种子导入、向量重建、复审与黑名单清理。
//! 从 console.rs 按运营用例纵切，路由继续由 console::console_routes 挂载。

use super::{audit, ApiError, ApiResult};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sousou_core::safety::{self, SafetySentinel};
use crate::AdminState;

// ----------------------------------------------------------------------------
// Prohibited keywords (editable lists behind the safety sentinel and curation)
// ----------------------------------------------------------------------------

fn keywords_payload() -> Value {
    let k = safety::current();
    json!({
        "categories": safety::CATEGORIES.iter().map(|c| json!({
            "id": c.id,
            "label": c.label,
            "description": c.description,
            "locked": c.locked,
            "terms": k.get(c.id).cloned().unwrap_or_default(),
        })).collect::<Vec<_>>(),
    })
}

pub(super) async fn list_keywords() -> ApiResult {
    Ok(Json(keywords_payload()))
}

/// Persists `next`, swaps it in, and audits the diff for one category.
async fn save_keywords(st: &AdminState, id: &str, before: &[String], next: safety::KeywordSets, action: &str) -> ApiResult {
    let value = serde_json::to_value(&next).map_err(|e| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    st.engine.storage.put_setting(safety::SETTINGS_KEY, &value).await?;
    let after = next.get(id).cloned().unwrap_or_default();
    safety::replace(next);
    let added: Vec<&String> = after.iter().filter(|t| !before.contains(t)).collect();
    let removed: Vec<&String> = before.iter().filter(|t| !after.contains(t)).collect();
    audit(st, action, &format!("keywords:{id}"), json!({ "added": added, "removed": removed })).await;
    Ok(Json(keywords_payload()))
}

#[derive(Deserialize)]
pub(super) struct UpdateKeywordsReq {
    terms: Vec<String>,
}

pub(super) async fn update_keywords(
    State(st): State<AdminState>,
    Path(id): Path<String>,
    Json(body): Json<UpdateKeywordsReq>,
) -> ApiResult {
    let current = safety::current();
    let before = current.get(&id).cloned().ok_or_else(|| ApiError::not_found(format!("keyword list {id}")))?;
    let mut next = (*current).clone();
    next.set_category(&id, &body.terms).map_err(ApiError::bad_request)?;
    save_keywords(&st, &id, &before, next, "keywords.update").await
}

pub(super) async fn reset_keywords(State(st): State<AdminState>, Path(id): Path<String>) -> ApiResult {
    let current = safety::current();
    let before = current.get(&id).cloned().ok_or_else(|| ApiError::not_found(format!("keyword list {id}")))?;
    let defaults = safety::KeywordSets::default();
    let mut next = (*current).clone();
    next.set_category(&id, defaults.get(&id).expect("known list")).map_err(ApiError::bad_request)?;
    save_keywords(&st, &id, &before, next, "keywords.reset").await
}

#[derive(Deserialize)]
pub(super) struct TestKeywordsReq {
    text: String,
}

/// Shows which rules a piece of text would trigger, for tuning the lists.
pub(super) async fn test_keywords(Json(body): Json<TestKeywordsReq>) -> ApiResult {
    use sousou_crawler::curation::{self, LanguageScope, PeerSample, Verdict};
    let text = body.text.chars().take(4000).collect::<String>();
    let as_block = |r: sousou_core::Result<()>| match r {
        Ok(()) => json!({ "blocked": false }),
        Err(e) => json!({ "blocked": true, "reason": e.to_string() }),
    };
    let sample = PeerSample { title: text.clone(), ..Default::default() };
    let verdict = match curation::rule_verdict(&sample, LanguageScope::Any) {
        Verdict::Accept => json!({ "decision": "accept" }),
        Verdict::Reject(reason, note) => json!({ "decision": "reject", "reason": reason.code(), "note": note }),
        Verdict::Review(note) => json!({ "decision": "review", "note": note }),
    };
    Ok(Json(json!({
        "content": as_block(SafetySentinel::check_text(&text)),
        "query": as_block(SafetySentinel::check_query(&text)),
        "age_review": SafetySentinel::needs_age_review(&text),
        "gambling_score": sousou_core::safety::gambling_score(&text),
        "fraud_hits": sousou_core::safety::fraud_hits(&text),
        "channel_verdict": verdict,
    })))
}

static REREVIEW_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static VECTOR_REBUILD_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// RAII 释放后台任务锁（S-6）：`Drop` 无条件把标志改回 `false`。
///
/// 旧写法在 `tokio::spawn` 的 async 块里手动 `store(false)`，只要中间 `?` / panic /
/// 早退就会永久把锁留在 `true`，之后所有请求都 409。把 guard move 进任务后，
/// 任务正常结束与 unwind（panic 会被 tokio task cancel 后 unwind drop 局部变量）都会释放锁。
struct RunningGuard(&'static std::sync::atomic::AtomicBool);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

#[derive(Deserialize)]
pub(super) struct SeedImportReq {
    text: String,
    /// Where the list came from ("tgstat", "seed" ...); shown in the crawl queue.
    #[serde(default)]
    source: Option<String>,
}

/// Bulk-queues public usernames found in pasted text (a TGStat ranking page, a list of
/// links). Seeds are ordinary discoveries: the size gate, curation and expansion rules all
/// apply, unlike a single admin "crawl this" which is trusted.
pub(super) async fn import_seeds(State(st): State<AdminState>, Json(req): Json<SeedImportReq>) -> ApiResult {
    let source = req
        .source
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty() && s.len() <= 20 && s.chars().all(|c| c.is_ascii_lowercase() || c == '_'))
        .filter(|s| !matches!(s.as_str(), "admin" | "user_submit"))
        .unwrap_or_else(|| "seed".to_string());
    let names = sousou_crawler::extract_seed_usernames(&req.text);
    if names.len() > 2000 {
        return Err(ApiError::bad_request("at most 2000 usernames per import"));
    }
    let mut queued = 0usize;
    for name in &names {
        let task = sousou_crawler::SnowballTarget::PublicUsername(name.clone()).to_crawl_task(&source, 60, None);
        if st.engine.storage.enqueue_crawl_task(task).await? {
            queued += 1;
        }
    }
    let detail = json!({ "source": source, "found": names.len(), "queued": queued, "already_known": names.len() - queued });
    audit(&st, "crawler.seed_import", &source, detail.clone()).await;
    Ok(Json(detail))
}

/// Re-embeds the whole index in the background (after switching the embedding model).
pub(super) async fn start_vector_rebuild(State(st): State<AdminState>) -> ApiResult {
    use std::sync::atomic::Ordering;
    if VECTOR_REBUILD_RUNNING.swap(true, Ordering::SeqCst) {
        return Err(ApiError::new(StatusCode::CONFLICT, "a vector rebuild is already running"));
    }
    // S-6：锁交给 guard；下面 `audit(...).await` 失败/返回错误时它会随作用域 drop 释放锁，
    // 否则标志会永久停在 `true`（后续请求全部 409）。
    let guard = RunningGuard(&VECTOR_REBUILD_RUNNING);
    audit(&st, "vectors.rebuild.start", "all_documents", json!({})).await;
    let st2 = st.clone();
    tokio::spawn(async move {
        // guard 移进任务：正常结束、提前 return、panic unwind 都会 drop → 释放锁。
        // 顺序固定为：跑任务 → audit → guard drop。
        let _guard = guard;
        let started = std::time::Instant::now();
        let result = st2.engine.rebuild_vectors().await;
        let detail = match result {
            Ok(n) => json!({ "vectors": n, "seconds": started.elapsed().as_secs() }),
            Err(e) => json!({ "error": e.to_string() }),
        };
        audit(&st2, "vectors.rebuild.done", "all_documents", detail).await;
    });
    Ok(Json(json!({ "started": true })))
}

#[derive(Deserialize, Default)]
pub(super) struct RereviewReq {
    /// Ask the AI reviewer again even for peers it accepted before.
    #[serde(default)]
    fresh_ai: bool,
}

/// Starts a background curation pass over every indexed peer (one at a time).
pub(super) async fn start_rereview(State(st): State<AdminState>, body: axum::body::Bytes) -> ApiResult {
    // The body is optional; an empty one (with or without a JSON content type) means defaults.
    let req: RereviewReq = if body.iter().all(u8::is_ascii_whitespace) {
        RereviewReq::default()
    } else {
        serde_json::from_slice(&body).map_err(|e| ApiError::bad_request(format!("invalid body: {e}")))?
    };
    let fresh_ai = req.fresh_ai;
    use std::sync::atomic::Ordering;
    if REREVIEW_RUNNING.swap(true, Ordering::SeqCst) {
        return Err(ApiError::new(StatusCode::CONFLICT, "a curation pass is already running"));
    }
    // S-6：同 `start_vector_rebuild`——锁由 guard 负责，`audit(...).await` 失败也不会泄漏。
    let guard = RunningGuard(&REREVIEW_RUNNING);
    audit(&st, "curation.rereview.start", "all_peers", json!({ "fresh_ai": fresh_ai })).await;
    let st2 = st.clone();
    tokio::spawn(async move {
        let _guard = guard;
        let result = st2.crawler.rereview_all(fresh_ai).await;
        let detail = match result {
            Ok(summary) => json!(summary),
            Err(e) => json!({ "error": e.to_string() }),
        };
        audit(&st2, "curation.rereview.done", "all_peers", detail).await;
    });
    Ok(Json(json!({ "started": true })))
}

pub(super) async fn remove_blacklist_rule(State(st): State<AdminState>, Path(id): Path<i64>) -> ApiResult {
    if !st.engine.storage.remove_blacklist_rule(id).await? {
        return Err(ApiError::not_found(format!("blacklist rule #{id}")));
    }
    audit(&st, "blacklist.remove", &format!("rule:{id}"), json!({})).await;
    Ok(Json(json!({ "removed": true })))
}
