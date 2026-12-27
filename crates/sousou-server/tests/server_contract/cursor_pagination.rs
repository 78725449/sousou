use sousou_core::*;
use sousou_index::SearchEngine;
use sousou_storage::MemoryStorage;
use std::collections::HashSet;
use std::sync::Arc;
fn cursor_peer(id: i64, username: &str, tier: &str) -> TgPeer {
    TgPeer {
        id,
        username: Some(username.into()),
        invite_hash: None,
        peer_type: "channel".into(),
        title: format!("Cursor {username}"),
        about: String::new(),
        member_count: 500,
        online_count: 0,
        avg_views: 100.0,
        active_posters_ratio: 0.0,
        tgcred_score: 0.5,
        quality_score: 0.5,
        impersonation_risk: false,
        is_nsfw: false,
        simhash: 0,
        status: PEER_STATUS_INDEXED.into(),
        tier: tier.into(),
        tier_since: Some(chrono::Utc::now()),
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: None,
        updated_at: chrono::Utc::now(),
    }
}

fn cursor_doc(peer_id: i64, n: i64) -> IndexedDocument {
    IndexedDocument {
        doc_id: format!("msg:{peer_id}:{n}"),
        doc_kind: DocKind::Post,
        peer_id,
        peer_username: Some(format!("cursor_chan_{}", peer_id.abs())),
        peer_title: format!("Cursor Channel {n}"),
        message_id: Some(n),
        url: format!("https://t.me/cursor_chan_{}/{n}", peer_id.abs()),
        title: format!("cursorstability unique result {n}"),
        body: format!("cursorstability stable pagination body number {n}"),
        media_codes: vec![],
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: "F".into(),
        status: PEER_STATUS_INDEXED.into(),
        gate_reason: String::new(),
        views: 100 + n as i32,
        forwards: n as i32,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: chrono::Utc::now(),
        indexed_at: chrono::Utc::now(),
    }
}

#[tokio::test]
async fn cursor_pagination_survives_concurrent_writes_and_deleted_docs_without_dup_or_miss() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage).await.unwrap();
    let mut weights = RankingWeights::default();
    weights.freshness_weight = 0.0;
    engine.update_weights(weights).await.unwrap();

    let mut original_ids: Vec<String> = Vec::new();
    for n in 1..=7 {
        let peer_id = -9000 - n;
        engine
            .ingest_peer(cursor_peer(
                peer_id,
                &format!("cursor_chan_{}", peer_id.abs()),
                "F",
            ))
            .await
            .unwrap();
        let doc = cursor_doc(peer_id, n);
        original_ids.push(doc.doc_id.clone());
        engine.ingest_document(doc).await.unwrap();
    }

    let base_req = || SearchRequest {
        raw_query: "cursorstability".into(),
        page_size: 2,
        bot_profile: BotProfileMode::FullAccess,
        record_search_log: false,
        ..Default::default()
    };
    let first = engine.search(base_req()).await.unwrap();
    assert_eq!(first.page_number, 1);
    assert_eq!(first.total_candidates, 7);
    assert!(first.total_pages >= 2);
    assert!(first.previous_cursor.is_none());
    let first_cursor = first
        .next_cursor
        .clone()
        .expect("cursor must be issued when more pages exist");
    assert!(
        first_cursor.starts_with("c1-"),
        "versioned cursor expected: {first_cursor}"
    );
    let first_ids: Vec<String> = first
        .hits
        .iter()
        .map(|h| h.document.doc_id.clone())
        .collect();
    assert_eq!(first_ids.len(), 2);

    // Delete a document that belongs to a later page, while concurrently adding new documents.
    let to_delete = original_ids
        .iter()
        .find(|id| !first_ids.contains(id))
        .cloned()
        .expect("a later-page doc to delete");
    let writer_engine = engine.clone();
    let delete_id = to_delete.clone();
    let writer = tokio::spawn(async move {
        for j in 1..=3 {
            tokio::time::sleep(std::time::Duration::from_millis(3)).await;
            let peer_id = -9200 - j;
            writer_engine
                .ingest_peer(cursor_peer(peer_id, &format!("cursor_new_{j}"), "D"))
                .await
                .unwrap();
            writer_engine
                .ingest_document(cursor_doc(peer_id, 100 + j))
                .await
                .unwrap();
        }
        writer_engine
            .takedown_documents(std::slice::from_ref(&delete_id))
            .await
            .unwrap();
    });

    let mut seen: HashSet<String> = first_ids.iter().cloned().collect();
    let mut cursor = Some(first_cursor);
    let mut page_number = 1usize;
    let mut page2_previous_cursor: Option<String> = None;
    while let Some(token) = cursor.take() {
        let mut req = base_req();
        req.cursor = Some(token);
        let page = engine.search(req).await.unwrap();
        page_number += 1;
        assert_eq!(page.page_number, page_number);
        assert_eq!(page.has_next_page, page.next_cursor.is_some());
        if page_number == 2 {
            page2_previous_cursor = page.previous_cursor.clone();
        }
        for hit in &page.hits {
            assert!(
                seen.insert(hit.document.doc_id.clone()),
                "duplicate doc across pages: {}",
                hit.document.doc_id
            );
        }
        cursor = page.next_cursor.clone();
    }
    writer.await.unwrap();

    assert!(page_number >= 2, "must have served multiple pages");
    assert_eq!(
        seen.len(),
        7,
        "pinned session must cover every original doc exactly once"
    );
    for id in &original_ids {
        assert!(
            seen.contains(id),
            "original doc missing from pinned pages: {id}"
        );
    }
    assert!(
        seen.contains(&to_delete),
        "deleted doc still served by its already-started cursor snapshot"
    );

    // Previous cursor returns to the exact same first page of this snapshot.
    let mut back_req = base_req();
    back_req.cursor = page2_previous_cursor;
    let back = engine.search(back_req).await.unwrap();
    assert_eq!(back.page_number, 1);
    let back_ids: Vec<String> = back
        .hits
        .iter()
        .map(|h| h.document.doc_id.clone())
        .collect();
    assert_eq!(back_ids, first_ids);

    // A new search sees the writes and no longer sees the deleted document.
    let fresh = engine
        .search(SearchRequest {
            raw_query: "cursorstability".into(),
            page_size: 20,
            bot_profile: BotProfileMode::FullAccess,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .unwrap();
    let fresh_ids: HashSet<String> = fresh
        .hits
        .iter()
        .map(|h| h.document.doc_id.clone())
        .collect();
    assert!(
        !fresh_ids.contains(&to_delete),
        "fresh search must hide deleted doc immediately"
    );
    for id in &original_ids {
        if id != &to_delete {
            assert!(
                fresh_ids.contains(id),
                "surviving original doc missing after writes: {id}"
            );
        }
    }
    for j in 1..=3 {
        let id = format!("msg:{}:{}", -9200 - j, 100 + j);
        assert!(
            fresh_ids.contains(&id),
            "newly written doc missing from fresh search: {id}"
        );
    }
    assert_eq!(fresh.total_candidates, 9);

    // A cursor is bound to its query/filter fingerprint and contract version.
    let token = first.next_cursor.clone().unwrap();
    let mismatched_query = engine
        .search(SearchRequest {
            raw_query: "different query".into(),
            page_size: 2,
            bot_profile: BotProfileMode::FullAccess,
            record_search_log: false,
            cursor: Some(token),
            ..Default::default()
        })
        .await;
    assert!(matches!(
        mismatched_query,
        Err(SousouError::InvalidCursor(_))
    ));
    let wrong_version = engine
        .search(SearchRequest {
            raw_query: "cursorstability".into(),
            page_size: 2,
            bot_profile: BotProfileMode::FullAccess,
            record_search_log: false,
            cursor: Some("c2-0000000000000000".into()),
            ..Default::default()
        })
        .await;
    assert!(matches!(wrong_version, Err(SousouError::InvalidCursor(_))));
}
