//! 主体增量采集的 Bot 入口（SubjectCollector 适配层）。
//!
//! 唯一实现：Bot 管理员收到的频道新帖 / 编辑帖 / 群消息都经这里转成同一个
//! `IndexedDocument`（doc_id = `msg:{peer_id}:{msg_id}`，与 Web 镜像 / MTProto 抓取一致），
//! 再走 SearchEngine 同一入库 / 标注 / 索引管线。
//!
//! 门禁：Bot 当前是管理员 + 主体已全量收录（F/E/D）且未被隐藏 + 未标记失权。

use chrono::{DateTime, Utc};
use sousou_core::peer_identity::{normalize_public_username, peer_id_for_username};
use sousou_core::{
    collector, DocKind, GroupSettings, IndexedDocument, MediaMeta, SubjectCollector, TgPeer,
    PEER_STATUS_INDEXED,
};
use teloxide::types::{ChatMember, ChatMemberKind, Message};

use crate::handlers::BotRuntimeContext;
use sousou_crawler::{FetchAdapter, FetchChannel, FetchInput, FetchOutput};

/// Bot 增量采集适配器：实现与 WebMirror / MTProto / 文章相同的抓取端口。
/// 这里只把已组装好的增量文档交回统一抓取契约，不重复入库逻辑。
pub struct BotIncrementalFetchAdapter;

#[async_trait::async_trait]
impl FetchAdapter for BotIncrementalFetchAdapter {
    fn channel(&self) -> FetchChannel {
        FetchChannel::BotIncremental
    }

    async fn fetch(&self, input: FetchInput) -> sousou_core::Result<FetchOutput> {
        match input {
            FetchInput::BotIncremental { document } => Ok(FetchOutput::Document {
                channel: FetchChannel::BotIncremental,
                document,
            }),
            _ => Err(sousou_core::SousouError::Config(
                "Bot 增量适配器收到不匹配的抓取请求".into(),
            )),
        }
    }
}

/// 一次增量采集所需的上下文（设置 + 主体 + 投影后的 SubjectCollector）。
pub struct ActiveSubject {
    pub settings: GroupSettings,
    pub peer: TgPeer,
    pub collector: SubjectCollector,
}

/// 从 Telegram 会话 ID 解析当前有效的主体增量采集上下文；不满足条件返回 None。
pub async fn active_subject(ctx: &BotRuntimeContext, chat_id: i64) -> Option<ActiveSubject> {
    let gs = ctx.engine.storage.get_group_settings(chat_id).await.ok().flatten()?;
    let username = normalize_public_username(gs.chat_username.as_deref()?);
    if username.is_empty() {
        return None;
    }
    let peer = ctx
        .engine
        .storage
        .find_peer_by_username(&username)
        .await
        .ok()
        .flatten()?;
    if !collector::collector_allows(&gs, &peer) {
        return None;
    }
    let collector = SubjectCollector::from_settings(chat_id, &ctx.endpoint.username, &gs);
    Some(ActiveSubject { settings: gs, peer, collector })
}

fn message_kind(msg: &Message) -> DocKind {
    if msg.video().is_some() {
        DocKind::Video
    } else if msg.photo().is_some() {
        DocKind::Photo
    } else if msg.audio().is_some() || msg.voice().is_some() {
        DocKind::Audio
    } else if msg.sticker().is_some() {
        DocKind::Sticker
    } else if msg.document().is_some() {
        DocKind::File
    } else {
        DocKind::Post
    }
}

pub fn message_text(msg: &Message) -> String {
    msg.text()
        .or_else(|| msg.caption())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn has_media(msg: &Message) -> bool {
    msg.video().is_some()
        || msg.photo().is_some()
        || msg.audio().is_some()
        || msg.voice().is_some()
        || msg.sticker().is_some()
        || msg.document().is_some()
}

/// `build_message_document` 的入参（§5.3 T4：8 参收成 1 个 request）。
pub struct MessageDocumentRequest<'a> {
    pub peer_id: i64,
    pub username: &'a str,
    pub peer_title: &'a str,
    pub tier: &'a str,
    pub msg_id: i64,
    pub published_at: DateTime<Utc>,
    pub doc_kind: DocKind,
    pub text: &'a str,
}

/// 把消息字段组装为统一内容文档（纯函数，便于单测与跨入口复用）。
pub fn build_message_document(req: &MessageDocumentRequest<'_>) -> IndexedDocument {
    let MessageDocumentRequest {
        peer_id,
        username,
        peer_title,
        tier,
        msg_id,
        published_at,
        doc_kind,
        text,
    } = req;
    let peer_id = *peer_id;
    let msg_id = *msg_id;
    let published_at = *published_at;
    let doc_kind = *doc_kind;
    let username = normalize_public_username(username);
    let text = text.trim();
    let first_line = text.lines().next().unwrap_or("").trim();
    let title = if first_line.is_empty() {
        format!("{peer_title} · {msg_id}")
    } else {
        first_line.chars().take(90).collect()
    };
    IndexedDocument {
        doc_id: format!("msg:{peer_id}:{msg_id}"),
        doc_kind,
        peer_id,
        peer_username: Some(username.clone()),
        peer_title: peer_title.to_string(),
        message_id: Some(msg_id),
        url: format!("https://t.me/{username}/{msg_id}"),
        title,
        body: text.to_string(),
        media_codes: Vec::new(),
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: tier.to_string(),
        views: 0,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        status: PEER_STATUS_INDEXED.to_string(),
        gate_reason: String::new(),
        published_at,
        indexed_at: Utc::now(),
    }
}

/// 把一条 Telegram 消息转换为统一内容文档；无正文且无媒体（服务消息）返回 None。
pub fn message_to_document(subject: &ActiveSubject, msg: &Message) -> Option<IndexedDocument> {
    let username = msg
        .chat
        .username()
        .map(normalize_public_username)
        .filter(|u| !u.is_empty())
        .or_else(|| subject.peer.username.as_deref().map(normalize_public_username))?;
    let text = message_text(msg);
    if text.is_empty() && !has_media(msg) {
        return None;
    }
    let peer_title = if subject.peer.title.trim().is_empty() {
        msg.chat.title().unwrap_or(&username).to_string()
    } else {
        subject.peer.title.clone()
    };
    Some(build_message_document(&MessageDocumentRequest {
        peer_id: subject.peer.id,
        username: &username,
        peer_title: &peer_title,
        tier: &subject.peer.tier,
        msg_id: msg.id.0 as i64,
        published_at: msg.date,
        doc_kind: message_kind(msg),
        text: &text,
    }))
}

/// 群内搜索触发词不是群内容：命中搜索触发规则的消息不进入内容库。
pub fn text_is_group_search_trigger(gs: &GroupSettings, prefixes: &[String], text: &str) -> bool {
    let trimmed = text.trim();
    if !gs.search_enabled || trimmed.starts_with('/') {
        return false;
    }
    match gs.trigger_mode.as_str() {
        "all" => true,
        "prefix" => prefixes.iter().any(|p| {
            trimmed
                .strip_prefix(p.as_str())
                .is_some_and(|rest| !rest.trim().is_empty())
        }),
        _ => false,
    }
}

/// 频道新帖 / 编辑帖 / 群消息的统一增量入库入口。
pub async fn archive_incoming_message(ctx: &BotRuntimeContext, msg: &Message) -> bool {
    let is_group = msg.chat.is_group() || msg.chat.is_supergroup();
    if is_group {
        let Some(from) = msg.from.as_ref() else {
            return false;
        };
        // 只归档真实成员发言：Bot、匿名管理员/频道身份、命令不进内容库。
        if from.is_bot || msg.sender_chat.is_some() {
            return false;
        }
        if msg
            .text()
            .map(|t| t.trim_start().starts_with('/'))
            .unwrap_or(false)
        {
            return false;
        }
        if let Some(text) = msg.text() {
            if let Some(gs) = ctx.engine.storage.get_group_settings(msg.chat.id.0).await.ok().flatten() {
                if text_is_group_search_trigger(&gs, &ctx.group_prefixes, text) {
                    return false;
                }
            }
        }
    }
    if !is_group && !msg.chat.is_channel() {
        return false;
    }
    let Some(subject) = active_subject(ctx, msg.chat.id.0).await else {
        return false;
    };
    let Some(document) = message_to_document(&subject, msg) else {
        return false;
    };
    let document = match BotIncrementalFetchAdapter
        .fetch(FetchInput::bot_incremental(document))
        .await
    {
        Ok(FetchOutput::Document { document, .. }) => document,
        Ok(_) => {
            tracing::warn!(
                "collector fetch returned non-document for chat {} msg {}",
                msg.chat.id.0,
                msg.id.0
            );
            return false;
        }
        Err(e) => {
            tracing::warn!(
                "collector fetch failed for chat {} msg {}: {e}",
                msg.chat.id.0,
                msg.id.0
            );
            return false;
        }
    };
    match ctx.engine.ingest_document(document).await {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!(
                "collector ingest failed for chat {} msg {}: {e}",
                msg.chat.id.0,
                msg.id.0
            );
            false
        }
    }
}

/// Telegram 管理员权限快照（can_* 权限位），存入 group_settings.bot_permissions。
pub fn permission_snapshot(member: &ChatMember) -> serde_json::Value {
    match &member.kind {
        ChatMemberKind::Owner(owner) => serde_json::json!({
            "is_admin": true,
            "is_owner": true,
            "is_anonymous": owner.is_anonymous,
        }),
        ChatMemberKind::Administrator(a) => serde_json::json!({
            "is_admin": true,
            "is_owner": false,
            "is_anonymous": a.is_anonymous,
            "can_be_edited": a.can_be_edited,
            "can_manage_chat": a.can_manage_chat,
            "can_change_info": a.can_change_info,
            "can_post_messages": a.can_post_messages,
            "can_edit_messages": a.can_edit_messages,
            "can_delete_messages": a.can_delete_messages,
            "can_post_stories": a.can_post_stories,
            "can_edit_stories": a.can_edit_stories,
            "can_delete_stories": a.can_delete_stories,
            "can_manage_video_chats": a.can_manage_video_chats,
            "can_invite_users": a.can_invite_users,
            "can_restrict_members": a.can_restrict_members,
            "can_pin_messages": a.can_pin_messages,
            "can_manage_topics": a.can_manage_topics,
            "can_promote_members": a.can_promote_members,
        }),
        ChatMemberKind::Member(_) => serde_json::json!({
            "is_admin": false,
            "is_member": true,
        }),
        ChatMemberKind::Restricted(r) => serde_json::json!({
            "is_admin": false,
            "is_member": r.is_member,
            "is_restricted": true,
        }),
        ChatMemberKind::Left => serde_json::json!({
            "is_admin": false,
            "is_member": false,
            "status": "left",
        }),
        ChatMemberKind::Banned(_) => serde_json::json!({
            "is_admin": false,
            "is_member": false,
            "status": "banned",
        }),
    }
}

/// 给定 chat 用户名时，解析其规范主体 ID；无用户名返回 None。
pub fn peer_id_of_chat_username(username: Option<&str>) -> Option<i64> {
    let u = normalize_public_username(username?);
    if u.is_empty() { None } else { Some(peer_id_for_username(&u)) }
}

#[cfg(test)]
mod tests {
    use sousou_core::CatalogStore;
    use super::*;

    fn subject(tier: &str, admin: bool, state: &str) -> ActiveSubject {
        ActiveSubject {
            settings: GroupSettings {
                chat_id: -100123,
                chat_username: Some("demo_chan".into()),
                bot_is_admin: admin,
                collector_state: state.into(),
                ..Default::default()
            },
            peer: TgPeer {
                id: peer_id_for_username("demo_chan"),
                username: Some("demo_chan".into()),
                invite_hash: None,
                peer_type: "channel".into(),
                title: "演示频道".into(),
                about: String::new(),
                member_count: 10,
                online_count: 1,
                avg_views: 0.0,
                active_posters_ratio: 0.0,
                tgcred_score: 0.0,
                quality_score: 0.5,
                impersonation_risk: false,
                is_nsfw: false,
                simhash: 0,
                status: PEER_STATUS_INDEXED.into(),
                tier: tier.into(),
                tier_since: None,
                resident_account_id: None,
                last_crawled_msg_id: 0,
                last_message_at: None,
                updated_at: Utc::now(),
            },
            collector: SubjectCollector::default(),
        }
    }

    #[test]
    fn document_uses_canonical_peer_id_and_tier() {
        let s = subject("F", true, "active");
        let doc = build_message_document(&MessageDocumentRequest {
            peer_id: s.peer.id,
            username: "Demo_Chan",
            peer_title: "演示频道",
            tier: "F",
            msg_id: 42,
            published_at: Utc::now(),
            doc_kind: DocKind::Post,
            text: "  第一行标题\n第二行正文  ",
        });
        assert_eq!(doc.doc_id, format!("msg:{}:42", s.peer.id));
        assert_eq!(doc.peer_id, s.peer.id);
        assert_eq!(doc.url, "https://t.me/demo_chan/42");
        assert_eq!(doc.title, "第一行标题");
        assert_eq!(doc.body, "第一行标题\n第二行正文");
        assert_eq!(doc.tier, "F");
        assert_ne!(doc.peer_id, s.settings.chat_id, "doc peer must not use Telegram chat id");
    }

    #[test]
    fn empty_message_title_falls_back_to_peer_and_msg_id() {
        let doc = build_message_document(&MessageDocumentRequest {
            peer_id: -5,
            username: "demo_chan",
            peer_title: "演示频道",
            tier: "E",
            msg_id: 7,
            published_at: Utc::now(),
            doc_kind: DocKind::Photo,
            text: "",
        });
        assert_eq!(doc.title, "演示频道 · 7");
        assert_eq!(doc.doc_id, "msg:-5:7");
    }

    #[test]
    fn gate_requires_admin_and_full_collection() {
        assert!(collector::collector_allows(&subject("F", true, "active").settings, &subject("F", true, "active").peer));
        assert!(!collector::collector_allows(&subject("G", true, "active").settings, &subject("G", true, "active").peer));
        assert!(!collector::collector_allows(&subject("F", false, "active").settings, &subject("F", false, "active").peer));
        assert!(!collector::collector_allows(&subject("F", true, "admin_lost").settings, &subject("F", true, "admin_lost").peer));
        assert!(!collector::collector_allows(&subject("F", true, "permission_lost").settings, &subject("F", true, "permission_lost").peer));
    }

    #[test]
    fn group_search_triggers_are_not_archived_as_content() {
        let mut gs = GroupSettings {
            search_enabled: true,
            trigger_mode: "prefix".into(),
            ..Default::default()
        };
        let prefixes = vec!["搜".to_string()];
        assert!(text_is_group_search_trigger(&gs, &prefixes, "搜 星际穿越"));
        assert!(!text_is_group_search_trigger(&gs, &prefixes, "今天看了星际穿越"));
        gs.trigger_mode = "all".into();
        assert!(text_is_group_search_trigger(&gs, &prefixes, "普通聊天"));
        gs.search_enabled = false;
        assert!(!text_is_group_search_trigger(&gs, &prefixes, "普通聊天"));
    }

    #[tokio::test]
    async fn bot_incremental_fetch_adapter_uses_unified_document_contract() {
        let doc = build_message_document(&MessageDocumentRequest {
            peer_id: 1,
            username: "sample",
            peer_title: "Sample",
            tier: "F",
            msg_id: 42,
            published_at: chrono::Utc::now(),
            doc_kind: DocKind::Post,
            text: "hello",
        });
        let output = BotIncrementalFetchAdapter
            .fetch(FetchInput::bot_incremental(doc))
            .await
            .unwrap();
        match output {
            FetchOutput::Document { channel, document } => {
                assert_eq!(channel, FetchChannel::BotIncremental);
                assert_eq!(document.doc_id, "msg:1:42");
            }
            _ => panic!("expected document output"),
        }
    }

    #[tokio::test]
    async fn incremental_ingest_is_idempotent_on_same_peer_message() {
        use std::sync::Arc;
        use sousou_index::SearchEngine;
        use sousou_storage::MemoryStorage;

        let storage = Arc::new(MemoryStorage::new());
        let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
        let sample = subject("F", true, "active");
        let peer_id = sample.peer.id;
        engine.ingest_peer(sample.peer.clone()).await.unwrap();

        let first = build_message_document(&MessageDocumentRequest {
            peer_id: peer_id,
            username: "demo_chan",
            peer_title: "演示频道",
            tier: "F",
            msg_id: 42,
            published_at: Utc::now(),
            doc_kind: DocKind::Post,
            text: "第一次抓取到的标题",
        });
        engine.ingest_document(first).await.unwrap();
        // 编辑帖：同一 peer_id + msg_id → 同一 doc_id，覆盖而不是新建第二条。
        let edited = build_message_document(&MessageDocumentRequest {
            peer_id: peer_id,
            username: "demo_chan",
            peer_title: "演示频道",
            tier: "F",
            msg_id: 42,
            published_at: Utc::now(),
            doc_kind: DocKind::Post,
            text: "编辑后的标题",
        });
        engine.ingest_document(edited).await.unwrap();

        let docs = storage.list_peer_top_documents(peer_id, 100).await.unwrap();
        let same: Vec<_> = docs
            .iter()
            .filter(|d| d.doc_id == format!("msg:{peer_id}:42"))
            .collect();
        assert_eq!(same.len(), 1, "same message must upsert, not duplicate");
        assert_eq!(same[0].title, "编辑后的标题");

        // 不是 Telegram chat_id 下的孤立主体：按规范主体 ID 可查到，chat_id 下没有内容。
        assert!(!storage
            .list_peer_top_documents(sample.settings.chat_id, 100)
            .await
            .unwrap()
            .iter()
            .any(|d| d.message_id == Some(42)));
    }

    #[test]
    fn chat_username_maps_to_canonical_peer_id() {
        let id = peer_id_of_chat_username(Some("@Demo_Chan")).unwrap();
        assert_eq!(id, peer_id_for_username("demo_chan"));
        assert!(peer_id_of_chat_username(None).is_none());
    }
}
