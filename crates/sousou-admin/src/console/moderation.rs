//! 审核与风控用例：举报处理、下架、Peer 审核与黑名单。
//! 从 console.rs 按治理用例纵切，路由仍由 console::console_routes 统一挂载。

use super::{
    audit, channel_names_map, clamp_limit, profile_json, status_filter, user_profiles_map, ApiError,
    ApiResult,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sousou_core::*;
use crate::AdminState;

// ----------------------------------------------------------------------------
// Moderation: reports, takedown, peers, blacklist
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct ReportsQuery {
    status: Option<String>,
    channel: Option<String>,
    source: Option<String>,
    /// 类型：channel / group
    kind: Option<String>,
    /// 内容：video / photo / music / message / file
    content: Option<String>,
    category: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
}

pub(super) async fn list_reports(
    State(st): State<AdminState>,
    Query(q): Query<ReportsQuery>,
) -> ApiResult {
    let status_filter = q
        .status
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|s| !s.is_empty() && s != "all");
    let channel_filter = q
        .channel
        .as_deref()
        .map(str::trim)
        .map(|v| v.trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let source_filter = q
        .source
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .and_then(|v| v.trim_start_matches('@').parse::<i64>().ok());
    let type_filter = q
        .kind
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|v| !v.is_empty() && v != "all");
    let content_filter = q
        .content
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|v| !v.is_empty() && v != "all");
    let category_filter = q
        .category
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .map(str::to_string);
    let limit = q.limit.unwrap_or(200).min(500);
    let needle = q
        .q
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| v.trim_start_matches('@').to_lowercase());

    let reports = st.engine.storage.list_reports(None, 1000).await?;
    let hot_categories = st
        .engine
        .storage
        .list_hot_categories()
        .await
        .unwrap_or_default();
    let category_by_id: std::collections::HashMap<i64, HotCategory> =
        hot_categories.iter().cloned().map(|c| (c.id, c)).collect();
    let category_names: std::collections::HashMap<i64, String> =
        hot_categories.iter().map(|c| (c.id, c.name.clone())).collect();

    let all_peers = st
        .engine
        .storage
        .search_peers_admin(None, None, 2000, 0)
        .await
        .unwrap_or_default();
    let mut peer_by_id: std::collections::HashMap<i64, PeerAdminView> =
        std::collections::HashMap::new();
    let mut peer_by_username: std::collections::HashMap<String, PeerAdminView> =
        std::collections::HashMap::new();
    for view in all_peers {
        if let Some(username) = view.peer.username.as_ref() {
            peer_by_username.insert(username.to_ascii_lowercase(), view.clone());
        }
        peer_by_id.insert(view.peer.id, view);
    }
    let reviews = st
        .engine
        .storage
        .list_admission_reviews(None, None, 5000, 0)
        .await
        .unwrap_or_default();
    let reviews_by_chat: std::collections::HashMap<i64, AdmissionReview> =
        reviews.into_iter().map(|r| (r.chat_id, r)).collect();
    let settings = st
        .engine
        .storage
        .list_group_settings()
        .await
        .unwrap_or_default();
    let settings_by_username: std::collections::HashMap<String, GroupSettings> = settings
        .into_iter()
        .filter_map(|g| {
                let key = g
                    .chat_username
                    .as_deref()
                    .map(|u| u.trim().trim_start_matches('@').to_ascii_lowercase())?;
                Some((key, g))
            })
        .collect();

    let mut doc_cache: std::collections::HashMap<String, Option<IndexedDocument>> =
        std::collections::HashMap::new();
    let mut items: Vec<Value> = Vec::new();
    let mut channels_set: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut sources_set: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    for report in reports {
        let target = report.target.trim().to_string();
        let mut peer_view: Option<PeerAdminView> = None;
        let mut doc: Option<IndexedDocument> = None;

        if let Ok(id) = target.parse::<i64>() {
            peer_view = peer_by_id.get(&id).cloned();
        }
        if peer_view.is_none()
            && doc.is_none()
            && target.contains(':')
            && !target.contains("://")
        {
            let maybe_doc = if let Some(cached) = doc_cache.get(&target) {
                cached.clone()
            } else {
                let d = st.engine.storage.get_document(&target).await.ok().flatten();
                doc_cache.insert(target.clone(), d.clone());
                d
            };
            if let Some(d) = maybe_doc {
                peer_view = peer_by_id.get(&d.peer_id).cloned();
                doc = Some(d);
            }
        }
        if peer_view.is_none() && doc.is_none() {
            if let Some(parsed) = parse_takedown_target(&target) {
                match parsed {
                    TakedownTarget::PeerId(id) => {
                        peer_view = peer_by_id.get(&id).cloned();
                    }
                    TakedownTarget::Username(username) => {
                        peer_view = peer_by_username
                            .get(&username.to_ascii_lowercase())
                            .cloned();
                    }
                    TakedownTarget::Message {
                        username,
                        message_id,
                    } => {
                        if let Some(pv) = peer_by_username
                            .get(&username.to_ascii_lowercase())
                            .cloned()
                        {
                            let doc_id = format!("msg:{}:{}", pv.peer.id, message_id);
                            let maybe_doc = if let Some(cached) = doc_cache.get(&doc_id) {
                                cached.clone()
                            } else {
                                let d = st
                                    .engine
                                    .storage
                                    .get_document(&doc_id)
                                    .await
                                    .ok()
                                    .flatten();
                                doc_cache.insert(doc_id.clone(), d.clone());
                                d
                            };
                            peer_view = Some(pv);
                            doc = maybe_doc;
                        }
                    }
                }
            }
        }

        let peer_id = peer_view
            .as_ref()
            .map(|v| v.peer.id)
            .or_else(|| doc.as_ref().map(|d| d.peer_id));
        let review = peer_id.and_then(|id| reviews_by_chat.get(&id));
        let gs = peer_view
            .as_ref()
            .and_then(|v| v.peer.username.as_deref())
            .or_else(|| doc.as_ref().and_then(|d| d.peer_username.as_deref()))
            .and_then(|u| {
                settings_by_username
                    .get(&u.trim().trim_start_matches('@').to_ascii_lowercase())
            });
        let channel = review
            .map(|r| {
                r.source_bot_username
                    .trim()
                    .trim_start_matches('@')
                    .to_string()
            })
            .filter(|s| !s.is_empty())
            .or_else(|| {
                report
                    .snapshot
                    .get("channel")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let submitted_by = review
            .map(|r| r.submitted_by)
            .filter(|uid| *uid > 0)
            .or_else(|| gs.map(|g| g.owner_tg_uid).filter(|uid| *uid > 0))
            .or_else(|| {
                report
                    .snapshot
                    .get("source")
                    .and_then(Value::as_i64)
                    .filter(|uid| *uid > 0)
            })
            .or_else(|| {
                if report.event_type == "report" {
                    report.reporter_uid.filter(|uid| *uid > 0)
                } else {
                    None
                }
            });
        if !channel.is_empty() {
            channels_set.insert(channel.clone());
        }
        if let Some(uid) = submitted_by {
            sources_set.insert(uid.to_string());
        }

        let peer_info = peer_view.as_ref().map(|v| &v.peer);
        let resource_kind = peer_info
            .map(|p| p.peer_type.clone())
            .or_else(|| {
                report
                    .snapshot
                    .get("resource_kind")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let resource_title = peer_info
            .map(|p| p.title.clone())
            .or_else(|| doc.as_ref().map(|d| d.peer_title.clone()))
            .or_else(|| {
                report
                    .snapshot
                    .get("resource_title")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let resource_username = peer_info
            .and_then(|p| p.username.clone())
            .or_else(|| doc.as_ref().and_then(|d| d.peer_username.clone()));
        let content_kind = doc
            .as_ref()
            .map(|d| match d.doc_kind {
                DocKind::Audio => "music".to_string(),
                DocKind::Post | DocKind::Article => "message".to_string(),
                other => other.as_str().to_string(),
            })
            .or_else(|| {
                report
                    .snapshot
                    .get("content_kind")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_default();
        let content_title = doc
            .as_ref()
            .map(|d| {
                if d.title.is_empty() {
                    d.peer_title.clone()
                } else {
                    d.title.clone()
                }
            })
            .or_else(|| peer_info.map(|p| p.title.clone()))
            .or_else(|| {
                report
                    .snapshot
                    .get("content_title")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| report.target.clone());
        let content_url = doc
            .as_ref()
            .map(|d| d.url.clone())
            .or_else(|| {
                peer_info
                    .and_then(|p| p.username.as_ref())
                    .map(|u| format!("https://t.me/{u}"))
            })
            .or_else(|| {
                report
                    .snapshot
                    .get("content_url")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| report.target.clone());

        let is_nsfw = peer_info.map(|p| p.is_nsfw).unwrap_or(false)
            || doc.as_ref().map(|d| d.is_nsfw).unwrap_or(false);
        let peer_category = peer_view.as_ref().and_then(|v| v.hot_category_id);
        let mut categories: Vec<Value> = Vec::new();
        if let Some(cat) = peer_category.and_then(|id| category_by_id.get(&id)) {
            categories.push(json!({
                "id": cat.id,
                "name": cat.name,
                "emoji": cat.emoji,
            }));
        }
        if is_nsfw
            && !categories
                .iter()
                .any(|c| c.get("name").and_then(Value::as_str) == Some("成人内容"))
        {
            categories.push(json!({
                "id": Value::Null,
                "name": "成人内容",
                "emoji": "🔞",
            }));
        }

        if let Some(stf) = status_filter.as_deref() {
            if report.status != stf {
                continue;
            }
        }
        if let Some(ch) = channel_filter.as_deref() {
            if channel.to_ascii_lowercase() != ch {
                continue;
            }
        }
        if let Some(uid) = source_filter {
            if submitted_by != Some(uid) {
                continue;
            }
        }
        if let Some(tf) = type_filter.as_deref() {
            if resource_kind != tf {
                continue;
            }
        }
        if let Some(cf) = content_filter.as_deref() {
            if content_kind != cf {
                continue;
            }
        }
        if let Some(cat) = category_filter.as_deref() {
            let ok = if cat == "none" {
                peer_category.is_none() && !is_nsfw
            } else {
                let selected_id = cat.parse::<i64>().ok();
                let selected_name = selected_id
                    .and_then(|id| category_names.get(&id))
                    .map(String::as_str);
                peer_category == selected_id
                    || (is_nsfw && selected_name == Some("成人内容"))
            };
            if !ok {
                continue;
            }
        }
        if let Some(nd) = needle.as_deref() {
            let hay = format!(
                "{} {} {} {} {} {} {} {} {}",
                channel,
                submitted_by.map(|u| u.to_string()).unwrap_or_default(),
                resource_kind,
                resource_title,
                resource_username.clone().unwrap_or_default(),
                content_kind,
                content_title,
                content_url,
                report.reason.to_lowercase(),
            )
            .to_ascii_lowercase();
            if !hay.contains(nd) {
                continue;
            }
        }

        items.push(json!({
            "id": report.id,
            "event_type": report.event_type,
            "reporter_uid": report.reporter_uid,
            "target": report.target,
            "reason": report.reason,
            "status": report.status,
            "resolution": report.resolution,
            "created_at": report.created_at,
            "resolved_at": report.resolved_at,
            "snapshot": report.snapshot,
            "channel": channel,
            "submitted_by": submitted_by,
            "resource_id": peer_id,
            "resource_kind": resource_kind,
            "resource_title": resource_title,
            "resource_username": resource_username,
            "content_kind": content_kind,
            "content_title": content_title,
            "content_url": content_url,
            "categories": categories,
        }));
    }

    items.truncate(limit);
    let channel_names = channel_names_map(&st).await;
    let report_uids: Vec<i64> = items
        .iter()
        .filter_map(|r| r.get("submitted_by").and_then(Value::as_i64))
        .filter(|u| *u > 0)
        .collect();
    let report_profiles = user_profiles_map(&st, &report_uids).await;
    for r in items.iter_mut() {
        let ch = r.get("channel").and_then(Value::as_str).unwrap_or("").to_string();
        let uid = r.get("submitted_by").and_then(Value::as_i64).filter(|u| *u > 0);
        if let Some(obj) = r.as_object_mut() {
            obj.insert(
                "channel_name".into(),
                json!(channel_names
                    .get(&ch.trim().trim_start_matches('@').to_ascii_lowercase())
                    .cloned()
                    .unwrap_or_default()),
            );
            obj.insert(
                "source_profile".into(),
                json!(uid.and_then(|u| report_profiles.get(&u)).map(profile_json)),
            );
        }
    }
    Ok(Json(json!({
        "items": items,
        "channels": channels_set.into_iter().collect::<Vec<_>>(),
        "sources": sources_set.into_iter().collect::<Vec<_>>(),
        "categories": hot_categories
            .iter()
            .map(|c| json!({ "id": c.id, "name": c.name, "emoji": c.emoji }))
            .collect::<Vec<_>>(),
    })))
}

/// What a takedown target string points at.
#[derive(Debug, PartialEq)]
pub enum TakedownTarget {
    PeerId(i64),
    Username(String),
    /// A single message: `t.me/<username>/<message_id>`.
    Message { username: String, message_id: i64 },
}

/// Parses `-100123`, `@name`, `name`, `https://t.me/name`, `t.me/s/name`, `t.me/name/42`.
pub fn parse_takedown_target(raw: &str) -> Option<TakedownTarget> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(id) = t.parse::<i64>() {
        return Some(TakedownTarget::PeerId(id));
    }
    let path = t
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.");
    let path = path
        .strip_prefix("t.me/")
        .or_else(|| path.strip_prefix("telegram.me/"))
        .unwrap_or(path);
    let path = path.strip_prefix("s/").unwrap_or(path);
    let path = path.trim_start_matches('@').trim_end_matches('/');
    let mut parts = path.split('/');
    let name = parts.next()?.split('?').next()?;
    let valid_name = name.len() >= 4
        && name.len() <= 32
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid_name {
        return None;
    }
    match parts.next().and_then(|m| m.split('?').next()?.parse::<i64>().ok()) {
        Some(message_id) => Some(TakedownTarget::Message {
            username: name.to_string(),
            message_id,
        }),
        None => Some(TakedownTarget::Username(name.to_string())),
    }
}

#[derive(Deserialize)]
pub(super) struct TakedownReq {
    #[serde(default)]
    target: String,
    #[serde(default)]
    doc_ids: Vec<String>,
    reason: String,
    /// Also add a blacklist rule so the peer stays out of crawl and search. Default true.
    blacklist: Option<bool>,
}

/// Executes a takedown and returns a JSON summary. Shared by `/takedown` and report resolution.
async fn execute_takedown(
    st: &AdminState,
    target: &str,
    doc_ids: &[String],
    reason: &str,
    blacklist: bool,
) -> std::result::Result<Value, ApiError> {
    let engine = &st.engine;
    if !doc_ids.is_empty() {
        let removed = engine.takedown_documents(doc_ids).await?;
        return Ok(json!({ "scope": "documents", "removed_documents": removed }));
    }
    let parsed = parse_takedown_target(target)
        .ok_or_else(|| ApiError::bad_request(format!("unrecognised takedown target: {target}")))?;
    match parsed {
        TakedownTarget::PeerId(peer_id) => {
            let removed = engine.takedown_peer(peer_id, reason, blacklist).await?;
            Ok(json!({ "scope": "peer", "peer_id": peer_id, "removed_documents": removed }))
        }
        TakedownTarget::Username(username) => {
            match engine.storage.find_peer_by_username(&username).await? {
                Some(peer) => {
                    let removed = engine.takedown_peer(peer.id, reason, blacklist).await?;
                    if blacklist {
                        engine.storage.add_blacklist_rule("username", &username, reason).await?;
                    }
                    Ok(json!({ "scope": "peer", "peer_id": peer.id, "username": username, "removed_documents": removed }))
                }
                None if blacklist => {
                    // Not indexed (yet): pre-emptively block it from ever being served.
                    engine.storage.add_blacklist_rule("username", &username, reason).await?;
                    Ok(json!({ "scope": "username_rule", "username": username, "removed_documents": 0 }))
                }
                None => Err(ApiError::not_found(format!("no indexed peer @{username}"))),
            }
        }
        TakedownTarget::Message { username, message_id } => {
            let peer = engine
                .storage
                .find_peer_by_username(&username)
                .await?
                .ok_or_else(|| ApiError::not_found(format!("no indexed peer @{username}")))?;
            let doc_id = format!("msg:{}:{}", peer.id, message_id);
            let removed = engine.takedown_documents(std::slice::from_ref(&doc_id)).await?;
            Ok(json!({ "scope": "message", "doc_id": doc_id, "removed_documents": removed }))
        }
    }
}

pub(super) async fn takedown(State(st): State<AdminState>, Json(body): Json<TakedownReq>) -> ApiResult {
    let reason = body.reason.trim();
    if reason.is_empty() {
        return Err(ApiError::bad_request("reason is required"));
    }
    let doc_ids: Vec<String> = body
        .doc_ids
        .iter()
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .collect();
    let summary = execute_takedown(&st, &body.target, &doc_ids, reason, body.blacklist.unwrap_or(true)).await?;
    audit(&st, "content.takedown", body.target.trim(), json!({ "reason": reason, "result": summary })).await;
    Ok(Json(summary))
}

#[derive(Deserialize)]
pub(super) struct ResolveReportReq {
    /// "dismiss" | "takedown" | "warn"
    action: String,
    #[serde(default)]
    note: String,
    blacklist: Option<bool>,
}

pub(super) async fn resolve_report(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<ResolveReportReq>,
) -> ApiResult {
    let note = body.note.trim();
    let (status, takedown, default_resolution) = match body.action.as_str() {
        "dismiss" => ("dismissed", None, ""),
        "warn" => ("warned", None, "已警告"),
        "takedown" => {
            let report = st
                .engine
                .storage
                .get_report(id)
                .await?
                .ok_or_else(|| ApiError::not_found(format!("report #{id}")))?;
            let reason = if note.is_empty() {
                format!("report #{id}: {}", report.reason)
            } else {
                format!("report #{id}: {note}")
            };
            let summary =
                execute_takedown(&st, &report.target, &[], &reason, body.blacklist.unwrap_or(true)).await?;
            ("resolved", Some(summary), "")
        }
        other => return Err(ApiError::bad_request(format!("unknown action: {other}"))),
    };
    let resolution = match &takedown {
        Some(summary) => format!("takedown: {summary}{}", if note.is_empty() { String::new() } else { format!(" — {note}") }),
        None => {
            if note.is_empty() {
                default_resolution.to_string()
            } else {
                note.to_string()
            }
        }
    };
    let report = st
        .engine
        .storage
        .resolve_report(id, status, &resolution)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("report #{id}")))?;
    audit(&st, "report.resolve", &format!("report:{id}"), json!({ "status": status, "note": note, "takedown": takedown })).await;
    Ok(Json(json!({ "report": report, "takedown": takedown })))
}

#[derive(Deserialize)]
pub(super) struct PeerParams {
    q: Option<String>,
    status: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
}

pub(super) async fn list_peers(State(st): State<AdminState>, Query(p): Query<PeerParams>) -> ApiResult {
    let peers = st
        .engine
        .storage
        .search_peers_admin(
            p.q.as_deref(),
            status_filter(&p.status),
            clamp_limit(p.limit, 50, 200),
            p.offset.unwrap_or(0),
        )
        .await?;
    Ok(Json(json!(peers)))
}

#[derive(Deserialize)]
pub(super) struct ReviewPeerReq {
    approve: bool,
    #[serde(default)]
    note: String,
}

/// Human decision on a channel held by curation (or any indexed peer). Approval makes it
/// searchable and recrawls it so its links are followed; rejection takes it down.
pub(super) async fn review_peer(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<ReviewPeerReq>,
) -> ApiResult {
    let note = body.note.trim().to_string();
    if !body.approve && note.is_empty() {
        return Err(ApiError::bad_request("a rejection needs a reason"));
    }
    let peer = st
        .engine
        .storage
        .get_peer(id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("peer {id}")))?;
    st.engine
        .storage
        .record_peer_review(&PeerReview {
            peer_id: id,
            verdict: if body.approve { "accept" } else { "reject" }.into(),
            reason_code: if body.approve { String::new() } else { "admin".into() },
            source: "admin".into(),
            note: note.clone(),
            reviewed_at: chrono::Utc::now(),
        })
        .await?;
    let removed = if body.approve {
        st.engine.storage.set_peer_status(id, PEER_STATUS_INDEXED).await?;
        // Paused crawler: the refresh loop picks the channel up once crawling is back on.
        if let Some(username) = peer.username.clone().filter(|_| st.config.crawler_enabled) {
            let crawler = st.crawler.clone();
            tokio::spawn(async move {
                if let Err(e) = crawler.process_target(&format!("@{username}")).await {
                    tracing::warn!("recrawl after approval of @{username} failed: {e}");
                }
            });
        }
        0
    } else {
        st.engine.takedown_peer(id, &format!("admin: {note}"), true).await?
    };
    audit(
        &st,
        if body.approve { "peer.approve" } else { "peer.reject" },
        &format!("peer:{id}"),
        json!({ "title": peer.title, "username": peer.username, "note": note }),
    )
    .await;
    Ok(Json(json!({ "approved": body.approve, "removed_documents": removed })))
}
