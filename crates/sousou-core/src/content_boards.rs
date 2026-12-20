//! 内容榜单统一构建（Admin / MiniApp `/api/rankings` 与 Bot 榜单页共用唯一实现）。
//!
//! 内容总榜 + 五类子榜（video / photo / music / message / file）只取已收录（active）内容，
//! 口径与「内容收录」页一致；排序默认按浏览量降序，其次转发降序与 doc_id。

use crate::models::{AdmissionReview, DocKind, IndexedDocument, TgPeer};
use crate::traits::StorageRepository;
use serde_json::{json, Value};
use std::collections::HashMap;

/// 内容总榜与五类子榜的固定键顺序。
pub const CONTENT_BOARD_KEYS: [&str; 6] = ["all", "video", "photo", "music", "message", "file"];
/// 单榜最多保留条数（Bot 分页与公开接口共用）。
pub const CONTENT_BOARD_LIMIT: usize = 50;

/// 频道/群组与收录内容统一的生命周期判定（Bot / Admin 共用）。
pub fn content_lifecycle_status(
    peer: Option<&TgPeer>,
    review: Option<&AdmissionReview>,
) -> &'static str {
    if let Some(p) = peer {
        if matches!(p.status.as_str(), "dead" | "blacklisted") {
            return "down";
        }
    }
    if let Some(r) = review {
        match r.flow_status.as_str() {
            "pending_review" => return "pending_review",
            "pending_rating" => return "pending_rating",
            "rejected" => return "rejected",
            "human_rejected" => return "human_rejected",
            "approved" => return "active",
            _ => {}
        }
    }
    match peer {
        Some(p) if p.status == "active" && p.is_collected_tier() => "active",
        Some(_) => "pending_review",
        None => "down",
    }
}

/// 文档类型 → 内容榜键；频道/群组/机器人等非内容类型返回 None。
pub fn content_board_kind(kind: DocKind) -> Option<&'static str> {
    match kind {
        DocKind::Video => Some("video"),
        DocKind::Photo => Some("photo"),
        DocKind::Audio => Some("music"),
        DocKind::Post | DocKind::Article => Some("message"),
        DocKind::File => Some("file"),
        _ => None,
    }
}

/// 单条收录内容 → 内容榜条目 JSON（字段与 `/api/rankings` 的 content_boards 完全同构）。
pub fn content_board_item(doc: &IndexedDocument, peer: Option<&TgPeer>) -> Option<Value> {
    let kind = content_board_kind(doc.doc_kind)?;
    let title = if doc.title.trim().is_empty() {
        doc.url.clone()
    } else {
        doc.title.clone()
    };
    Some(json!({
        "doc_id": doc.doc_id,
        "kind": kind,
        "title": title,
        "url": doc.url,
        "views": doc.views,
        "forwards": doc.forwards,
        "replies": doc.replies,
        "is_nsfw": doc.is_nsfw,
        "published_at": doc.published_at.to_rfc3339(),
        "source_peer_id": doc.peer_id,
        "source_peer_title": peer.map(|p| p.title.clone()),
        "source_peer_username": peer.and_then(|p| p.username.clone()),
        "avg_views": doc.views,
    }))
}

fn content_timestamp(it: &Value) -> i64 {
    it.get("published_at")
        .and_then(Value::as_str)
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
        .map(|dt| dt.timestamp())
        .unwrap_or(0)
}

/// 综合排序（默认）：浏览量 → 转发 → doc_id；最新排序：published_at 降序（稳定）。
pub fn sort_content_items(items: &mut [Value], sort: &str) {
    if sort == "new" {
        items.sort_by(|a, b| content_timestamp(b).cmp(&content_timestamp(a)));
        return;
    }
    items.sort_by(|a, b| {
        b.get("views")
            .and_then(Value::as_i64)
            .unwrap_or(0)
            .cmp(&a.get("views").and_then(Value::as_i64).unwrap_or(0))
            .then_with(|| {
                b.get("forwards")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .cmp(&a.get("forwards").and_then(Value::as_i64).unwrap_or(0))
            })
            .then_with(|| {
                a.get("doc_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .cmp(b.get("doc_id").and_then(Value::as_str).unwrap_or(""))
            })
    });
}

/// 构建内容总榜与五类子榜（只取已收录 active 内容）。返回值可直接序列化为
/// `/api/rankings` 的 `content_boards`；Bot 榜单页读取同一份数据。
pub async fn build_content_boards(storage: &dyn StorageRepository) -> serde_json::Map<String, Value> {
    const CONTENT_DOC_KINDS: [DocKind; 6] = [
        DocKind::Video,
        DocKind::Photo,
        DocKind::Audio,
        DocKind::Post,
        DocKind::Article,
        DocKind::File,
    ];
    let docs = storage
        .list_documents_admin(&CONTENT_DOC_KINDS, 4000, 0)
        .await
        .unwrap_or_default();
    let peer_ids: Vec<i64> = docs.iter().map(|d| d.peer_id).collect();
    let peers: HashMap<i64, TgPeer> = storage
        .get_peers_batch(&peer_ids)
        .await
        .unwrap_or_default()
        .into_iter()
        .collect();
    let reviews: HashMap<i64, AdmissionReview> = storage
        .list_admission_reviews(None, None, 5000, 0)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|r| (r.chat_id, r))
        .collect();
    let mut items: Vec<Value> = docs
        .iter()
        .filter_map(|d| {
            let peer = peers.get(&d.peer_id);
            if content_lifecycle_status(peer, reviews.get(&d.peer_id)) != "active" {
                return None;
            }
            content_board_item(d, peer)
        })
        .collect();
    sort_content_items(&mut items, "rel");

    let mut boards = serde_json::Map::new();
    for key in CONTENT_BOARD_KEYS {
        let mut board: Vec<Value> = items
            .iter()
            .filter(|it| key == "all" || it.get("kind").and_then(Value::as_str) == Some(key))
            .take(CONTENT_BOARD_LIMIT)
            .cloned()
            .collect();
        for (i, it) in board.iter_mut().enumerate() {
            if let Some(map) = it.as_object_mut() {
                map.insert("rank".to_string(), json!(i + 1));
            }
        }
        boards.insert(key.to_string(), Value::Array(board));
    }
    boards
}
