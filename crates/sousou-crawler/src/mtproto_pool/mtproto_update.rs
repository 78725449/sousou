//! MTProto 实时 update 链路（C-1）：`sender_pool.updates` 流的消费与删除/编辑落库映射。
//!
//! 由 `mtproto_pool.rs`（父模块）`mod mtproto_update;` 挂载；父文件只调用一次
//! `spawn_update_listener`（在 `load_session` 里），其余都是本文件私有 helper。
//!
//! - `Update::MessageDeleted`（频道/群消息删除）→ 写 `crawl_sync_changes` 删除缓冲
//!   （`doc_id = msg:<peer_id>:<msg_id>`），下次发布/回放时按删除墓碑隐藏对应文档；
//! - `Update::MessageEdited` → update 里只有消息片段，无法重建完整 `IndexedDocument`，
//!   因此把该主体重新入队做一次刷新采集（刷新首屏会带上被编辑的消息）。
//!
//! 映射：update 只带真实 `channel_id`，用会话缓存/`resolve_peer` 反查 `username`
//! （本模块只处理有公开用户名的频道；无用户名的私密群不在增量同步范围内）。

use grammers_client::update::Update;
use grammers_client::Client;
use grammers_mtsender::UpdatesConfiguration;
use grammers_session::storages::MemorySession;
use grammers_session::types::PeerId;
use grammers_session::Session;
use grammers_session::updates::UpdatesLike;
use std::collections::HashMap;
use std::sync::Arc;
use sousou_core::*;
use tracing::warn;

/// 启动 MTProto 实时 update 监听任务（由 `mtproto_pool::load_session` 调用一次）。
pub(super) fn spawn_update_listener(
    client: Client,
    session: Arc<MemorySession>,
    storage: Arc<dyn StorageRepository>,
    updates_rx: tokio::sync::mpsc::Receiver<UpdatesLike>,
) {
    tokio::spawn(async move {
        let mut stream = match client
            .stream_updates(updates_rx, UpdatesConfiguration { catch_up: false })
            .await
        {
            Ok(stream) => stream,
            Err(e) => {
                warn!("mtproto update stream unavailable: {e}");
                return;
            }
        };
        let mut channel_usernames: HashMap<i64, String> = HashMap::new();
        loop {
            match stream.next().await {
                Ok(Update::MessageDeleted(deleted)) => {
                    let Some(channel_id) = deleted.channel_id() else {
                        continue;
                    };
                    let username = match channel_usernames.get(&channel_id) {
                        Some(u) => Some(u.clone()),
                        None => {
                            let found = resolve_channel_username(&client, &session, channel_id).await;
                            if let Some(u) = &found {
                                channel_usernames.insert(channel_id, u.clone());
                            }
                            found
                        }
                    };
                    let Some(username) = username else { continue };
                    for (subject_key, doc_id, msg_id, dedupe_key) in
                        delete_buffer_entries(&username, channel_id, deleted.messages())
                    {
                        if let Err(e) = crate::incremental_sync::buffer_subject_delete(
                            storage.as_ref(),
                            &subject_key,
                            &doc_id,
                            Some(msg_id),
                            &dedupe_key,
                        )
                        .await
                        {
                            warn!("could not buffer mtproto delete {doc_id}: {e}");
                        }
                    }
                }
                Ok(Update::MessageEdited(edited)) => {
                    let Some(channel_id) = edited.peer_id().bare_id() else {
                        continue;
                    };
                    let username = match channel_usernames.get(&channel_id) {
                        Some(u) => Some(u.clone()),
                        None => {
                            let found = resolve_channel_username(&client, &session, channel_id).await;
                            if let Some(u) = &found {
                                channel_usernames.insert(channel_id, u.clone());
                            }
                            found
                        }
                    };
                    if let Some(username) = username {
                        let task = crate::discovery::SnowballTarget::PublicUsername(username)
                            .to_crawl_task_typed(CrawlSource::Snowball, 40, None);
                        let _ = storage.enqueue_crawl_task(task).await;
                    }
                }
                Ok(_) => {}
                Err(e) => {
                    warn!("mtproto update stream ended: {e}");
                    break;
                }
            }
        }
    });
}

/// 删除 update → 增量同步缓冲条目的纯映射：
/// `subject_key`（`@username`）/ `doc_id`（`msg:<peer_id>:<msg_id>`）/ `msg_id` / `dedupe_key`。
/// 抽成纯函数便于单测（真实链路只做 IO 与调用）。
fn delete_buffer_entries(
    username: &str,
    channel_id: i64,
    message_ids: &[i32],
) -> Vec<(String, String, i64, String)> {
    let subject_key = format!("@{}", username.to_ascii_lowercase());
    let peer_id = crate::web_mirror::deterministic_peer_id(username);
    message_ids
        .iter()
        .map(|msg_id| {
            (
                subject_key.clone(),
                format!("msg:{peer_id}:{msg_id}"),
                *msg_id as i64,
                format!("mtproto:delete:{channel_id}:{msg_id}"),
            )
        })
        .collect()
}

/// 把 update 里的真实 `channel_id` 反查成公开用户名（先查会话缓存的 `PeerRef`，没有就 ambient 引用）。
async fn resolve_channel_username(
    client: &Client,
    session: &MemorySession,
    channel_id: i64,
) -> Option<String> {
    let peer_id = PeerId::channel(channel_id)?;
    let peer_ref = session
        .peer_ref(peer_id)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| peer_id.to_ambient_ref());
    let peer = client.resolve_peer(peer_ref).await.ok()?;
    peer.username().map(|u| u.to_string())
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn delete_updates_map_to_incremental_sync_buffer_entries() {
        let entries = delete_buffer_entries("My_Chan", 1234567890, &[7, 9]);
        assert_eq!(entries.len(), 2);
        let (subject, doc_id, msg_id, dedupe) = &entries[0];
        assert_eq!(subject, "@my_chan", "subject key is lowercase @username");
        assert_eq!(*msg_id, 7);
        assert!(doc_id.starts_with("msg:"), "doc id follows msg:<peer_id>:<msg_id>: {doc_id}");
        assert!(doc_id.ends_with(":7"), "{doc_id}");
        assert_eq!(dedupe, "mtproto:delete:1234567890:7");
        assert_eq!(entries[1].3, "mtproto:delete:1234567890:9");
        // 同一 chat 的 peer_id 必须与 WebMirror 路径一致（同一 doc_id 才能命中同一文档）。
        let peer_id = crate::web_mirror::deterministic_peer_id("My_Chan");
        assert_eq!(doc_id, &format!("msg:{peer_id}:7"));
    }
}
