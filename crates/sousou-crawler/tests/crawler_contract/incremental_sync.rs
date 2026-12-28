//! RI-03：刷新发现消息缺口 → 有界回填 → 回填期间删除进入缓冲 → 发布后隐藏且不可复活。

use async_trait::async_trait;
use chrono::Utc;
use sousou_core::*;
use sousou_crawler::{
    buffer_subject_delete, replay_subject_changes, FetchAdapter, FetchChannel, FetchInput,
    FetchOutput, FetchRegistry, SubjectFetchMode, ThreeChannelCrawler,
};
use sousou_index::SearchEngine;
use sousou_storage::MemoryStorage;
use sousou_crawler::web_mirror::{AccountKind, WebMirrorCrawlOutput};
use std::sync::{Arc, Mutex};

fn doc(peer_id: i64, msg_id: i64, body: String) -> IndexedDocument {
    IndexedDocument {
        doc_id: format!("msg:{peer_id}:{msg_id}"),
        doc_kind: DocKind::Post,
        peer_id,
        peer_username: Some("gap_chan".into()),
        peer_title: "Gap Channel".into(),
        message_id: Some(msg_id),
        url: format!("https://t.me/gap_chan/{msg_id}"),
        title: format!("帖子 {msg_id}"),
        body,
        media_codes: Vec::new(),
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: String::new(),
        status: PEER_STATUS_INDEXED.into(),
        gate_reason: String::new(),
        views: 0,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: Utc::now(),
        indexed_at: Utc::now(),
    }
}

fn channel_output(peer_id: i64, ids: std::ops::RangeInclusive<i64>) -> WebMirrorCrawlOutput {
    let documents: Vec<IndexedDocument> = ids
        .map(|id| {
            let body = if id == 103 {
                format!("DELETEDMARKER 回填内容 {id} 这是一段用于测试增量同步删除回放的中文频道正文")
            } else {
                format!("正常频道更新内容 {id} 这是一段用于测试增量同步回填的中文频道正文，内容足够长以避免低质噪音判定")
            };
            doc(peer_id, id, body)
        })
        .collect();
    let max_id = documents.iter().filter_map(|d| d.message_id).max().unwrap_or(0) as i32;
    WebMirrorCrawlOutput {
        kind: AccountKind::Channel,
        primary_username: None,
        peer: TgPeer {
            id: peer_id,
            username: Some("gap_chan".into()),
            invite_hash: None,
            peer_type: "channel".into(),
            title: "Gap Channel".into(),
            about: "中文频道，持续分享正常资讯与更新内容，适合测试增量同步流程".into(),
            member_count: 5000,
            online_count: 100,
            avg_views: 100.0,
            active_posters_ratio: 0.0,
            tgcred_score: 0.3,
            quality_score: 0.7,
            impersonation_risk: false,
            is_nsfw: false,
            simhash: 0,
            status: PEER_STATUS_INDEXED.into(),
            tier: String::new(),
            tier_since: None,
            resident_account_id: None,
            last_crawled_msg_id: max_id,
            last_message_at: Some(Utc::now()),
            updated_at: Utc::now(),
        },
        documents,
        forward_usernames: Vec::new(),
        snowball_targets: Vec::new(),
        history_complete: false,
    }
}

struct ScriptedWebMirror {
    peer_id: i64,
    storage: Arc<MemoryStorage>,
    calls: Mutex<Vec<(i64, i64, usize)>>,
}

#[async_trait]
impl FetchAdapter for ScriptedWebMirror {
    fn channel(&self) -> FetchChannel {
        FetchChannel::WebMirror
    }

    async fn fetch(&self, input: FetchInput) -> Result<FetchOutput> {
        match input {
            FetchInput::PublicSubject {
                mode: SubjectFetchMode::FirstPage,
                ..
            } => Ok(FetchOutput::Subject(channel_output(self.peer_id, 106..=110))),
            FetchInput::PublicBackfill {
                before_msg_id,
                stop_at_msg_id,
                max_messages,
                ..
            } => {
                self.calls
                    .lock()
                    .unwrap()
                    .push((before_msg_id, stop_at_msg_id, max_messages));
                buffer_subject_delete(
                    self.storage.as_ref(),
                    "@gap_chan",
                    &format!("msg:{}:103", self.peer_id),
                    Some(103),
                    "delete:103:v1",
                )
                .await?;
                Ok(FetchOutput::Subject(channel_output(self.peer_id, 101..=105)))
            }
            other => Err(SousouError::Config(format!(
                "scripted web mirror got unexpected input: {:?}",
                other.channel()
            ))),
        }
    }
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn gap_backfill_replays_delete_from_buffer_and_stale_republish_stays_hidden() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let peer_id = peer_id_for_username("gap_chan");

    storage
        .record_peer_review(&PeerReview {
            peer_id,
            verdict: "accept".into(),
            reason_code: String::new(),
            source: "admin".into(),
            note: "ri-03 test".into(),
            reviewed_at: Utc::now(),
        })
        .await
        .unwrap();
    assert!(storage
        .upsert_crawl_checkpoint(
            &CrawlCheckpoint {
                subject_key: "@gap_chan".into(),
                newest_cursor: 100,
                oldest_cursor: 0,
                pending_gaps: Vec::new(),
                updated_at: None,
            },
            None,
        )
        .await
        .unwrap());

    let mut config = AppConfig::from_env();
    config.database_url = None;
    config.bot_endpoints.clear();
    config.crawler_max_history_messages = 5;
    let mut crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let fake = Arc::new(ScriptedWebMirror {
        peer_id,
        storage: storage.clone(),
        calls: Mutex::new(Vec::new()),
    });
    let mut registry = FetchRegistry::new();
    registry.register(fake.clone());
    Arc::get_mut(&mut crawler).expect("unique crawler").set_fetch_registry(registry);

    let task = CrawlTask {
        target: "@gap_chan".into(),
        source: CrawlSource::Admin,
        priority: 90,
        submitted_by: None,
        stage: "shallow".into(),
        meta: Default::default(),
    };
    crawler.crawl(&task).await.unwrap();
    assert_eq!(
        *fake.calls.lock().unwrap(),
        vec![(106, 101, 5)],
        "refresh found gap 101..105 and requested one bounded backfill slice"
    );
    let cp = storage.get_crawl_checkpoint("@gap_chan").await.unwrap().unwrap();
    assert_eq!(cp.newest_cursor, 110);
    assert!(cp.pending_gaps.is_empty(), "gap closed after bounded backfill reached low bound");
    let stored_ids = storage.list_peer_document_ids(peer_id).await.unwrap();
    assert_eq!(
        stored_ids.iter().filter(|id| id.starts_with("msg:")).count(),
        10,
        "first page + backfilled messages are stored once (upsert by doc_id)"
    );

    let deleted_id = format!("msg:{peer_id}:103");
    let deleted = storage.get_document(&deleted_id).await.unwrap().unwrap();
    assert_eq!(deleted.status, PEER_STATUS_HIDDEN);
    assert_eq!(deleted.gate_reason, SOURCE_DELETED_GATE_REASON);
    assert!(
        storage.list_pending_crawl_sync_changes("@gap_chan", 10).await.unwrap().is_empty(),
        "buffered change was replayed and acknowledged"
    );
    assert_eq!(
        storage.list_crawl_sync_deletions("@gap_chan").await.unwrap().len(),
        1,
        "delete tombstone remains for stale backfill protection"
    );
    let hits = engine
        .search(SearchRequest {
            raw_query: "DELETEDMARKER".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(hits.hits.iter().all(|h| h.document.doc_id != deleted_id));

    // 旧节点/重试若再次送入同一条已删除内容，统一入库门禁必须保持 hidden + source_deleted。
    let mut stale = deleted.clone();
    stale.status = PEER_STATUS_INDEXED.into();
    stale.gate_reason = String::new();
    stale.body = "DELETEDMARKER stale backfill should not resurrect".into();
    engine
        .publish_documents_with_checkpoint(vec![stale], None, "stale-node", None)
        .await
        .unwrap();
    let after = storage.get_document(&deleted_id).await.unwrap().unwrap();
    assert_eq!(after.status, PEER_STATUS_HIDDEN);
    assert_eq!(after.gate_reason, SOURCE_DELETED_GATE_REASON);

    // 发布后再到删除也能回放：删除墓碑/隐藏状态立刻生效。
    let other_id = format!("msg:{peer_id}:105");
    buffer_subject_delete(
        storage.as_ref(),
        "@gap_chan",
        &other_id,
        Some(105),
        "delete:105:v1",
    )
    .await
    .unwrap();
    let replay = replay_subject_changes(engine.as_ref() as &dyn sousou_core::IndexPort, "@gap_chan", "node-test", None)
        .await
        .unwrap();
    assert!(replay.deletes >= 1);
    assert_eq!(
        storage.get_document(&other_id).await.unwrap().unwrap().status,
        PEER_STATUS_HIDDEN
    );

    // 编辑缓冲同样经统一发布口回放，且不改变已删除墓碑的优先级。
    let edit_id = format!("msg:{peer_id}:104");
    let mut edited = storage.get_document(&edit_id).await.unwrap().unwrap();
    edited.title = "已编辑帖子 104".into();
    edited.body = "EDITEDMARKER 已编辑内容 这是一段用于验证编辑事件回放的中文频道正文，内容足够长避免低质噪音".into();
    let edit = CrawlSyncChange::edit("@gap_chan", &edited, "edit:104:v1").unwrap();
    storage.append_crawl_sync_change(&edit).await.unwrap();
    let replay = replay_subject_changes(engine.as_ref() as &dyn sousou_core::IndexPort, "@gap_chan", "node-test", None)
        .await
        .unwrap();
    assert!(replay.edits >= 1);
    let saved = storage.get_document(&edit_id).await.unwrap().unwrap();
    assert_eq!(saved.body, edited.body);
    assert_eq!(saved.title, edited.title);
}
