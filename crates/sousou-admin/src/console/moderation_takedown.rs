//! 审核执行面：下架目标解析、下架执行与举报结案。
//! 从 moderation.rs 拆出，仅在本模块内可见（`pub(super)`），
//! 对外路径仍由 `console::moderation` 与 `console::*` 转出。

use super::{audit, ApiError, ApiResult};
use axum::{
    extract::{Path, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use crate::AdminState;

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
pub(super) async fn execute_takedown(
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
