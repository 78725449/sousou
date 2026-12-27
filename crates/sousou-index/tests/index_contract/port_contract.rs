use async_trait::async_trait;
use sousou_core::{PeersStore};
use parking_lot::Mutex;
use sousou_core::{
    BotProfileMode, DocKind, DocumentProjection, IndexedDocument, MediaMeta, PublishReceipt,
    RankingWeights, StorageRepository, TgPeer,
};
use sousou_index::{IndexStatsPort, LexicalIndex, MultiBackendEmbedder, SearchEngine, VectorIndex};
use sousou_storage::MemoryStorage;
use std::sync::Arc;

#[derive(Default)]
struct StubLexical {
    upserts: Mutex<Vec<String>>,
    removes: Mutex<Vec<String>>,
}

#[async_trait]
impl IndexStatsPort for StubLexical {
    async fn peer_index_stats(
        &self,
        _peer_ids: Option<&[i64]>,
    ) -> sousou_core::Result<Vec<sousou_core::PeerIndexStats>> {
        Ok(Vec::new())
    }
}

#[async_trait]
impl LexicalIndex for StubLexical {
    async fn upsert_document(
        &self,
        doc: &IndexedDocument,
    ) -> sousou_core::Result<Option<PublishReceipt>> {
        self.upserts.lock().push(doc.doc_id.clone());
        Ok(None)
    }

    async fn upsert_documents(
        &self,
        docs: &[IndexedDocument],
    ) -> sousou_core::Result<Option<PublishReceipt>> {
        self.upserts
            .lock()
            .extend(docs.iter().map(|doc| doc.doc_id.clone()));
        Ok(None)
    }

    async fn upsert_document_projected(
        &self,
        doc: &IndexedDocument,
        _projection: &DocumentProjection,
    ) -> sousou_core::Result<Option<PublishReceipt>> {
        self.upserts.lock().push(doc.doc_id.clone());
        Ok(None)
    }

    async fn upsert_documents_projected(
        &self,
        docs: &[(&IndexedDocument, &DocumentProjection)],
    ) -> sousou_core::Result<Option<PublishReceipt>> {
        self.upserts
            .lock()
            .extend(docs.iter().map(|(doc, _)| doc.doc_id.clone()));
        Ok(None)
    }

    async fn remove_documents(&self, doc_ids: &[String]) -> sousou_core::Result<()> {
        self.removes.lock().extend(doc_ids.iter().cloned());
        Ok(())
    }
}

#[derive(Default)]
struct StubVector {
    upserts: Mutex<Vec<(String, usize)>>,
    removes: Mutex<Vec<String>>,
}

#[async_trait]
impl VectorIndex for StubVector {
    async fn upsert_vector(
        &self,
        doc: &IndexedDocument,
        vector: &[f32],
    ) -> sousou_core::Result<()> {
        self.upserts
            .lock()
            .push((doc.doc_id.clone(), vector.len()));
        Ok(())
    }

    async fn remove_documents(&self, doc_ids: &[String]) -> sousou_core::Result<()> {
        self.removes.lock().extend(doc_ids.iter().cloned());
        Ok(())
    }
}

fn sample_doc() -> IndexedDocument {
    let now = chrono::Utc::now();
    IndexedDocument {
        doc_id: "msg:-7:1".into(),
        doc_kind: DocKind::Channel,
        peer_id: -7,
        peer_username: Some("demo".into()),
        peer_title: "Demo".into(),
        message_id: Some(1),
        url: "https://t.me/demo/1".into(),
        title: "Rust Search Community".into(),
        body: "A clean community for Rust search engine enthusiasts.".into(),
        status: "indexed".into(),
        media_codes: Vec::new(),
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: false,
        has_vector: false,
        tier: String::new(),
        gate_reason: String::new(),
        views: 0,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: now,
        indexed_at: now,
    }
}

#[tokio::test]
async fn remote_indexer_and_vector_stub_ports_receive_search_engine_writes() {
    let storage = Arc::new(MemoryStorage::new());
    let lexical = Arc::new(StubLexical::default());
    let vector = Arc::new(StubVector::default());
    let embedder = MultiBackendEmbedder::new_feature_hash(256);
    let weights = Arc::new(parking_lot::RwLock::new(RankingWeights::default()));
    let engine = SearchEngine::from_ports(
        storage,
        embedder,
        lexical.clone(),
        vector.clone(),
        Vec::new(),
        weights,
        None,
    )
    .await
    .expect("build engine from remote-shaped ports");

    engine.ingest_document(sample_doc()).await.expect("ingest");
    assert_eq!(lexical.upserts.lock().as_slice(), &["msg:-7:1"]);
    assert_eq!(vector.upserts.lock().len(), 1);
    assert_eq!(vector.upserts.lock()[0].0, "msg:-7:1");
    assert_eq!(vector.upserts.lock()[0].1, 256);

    engine
        .takedown_documents(&["msg:-7:1".to_string()])
        .await
        .expect("takedown");
    assert_eq!(lexical.removes.lock().as_slice(), &["msg:-7:1"]);
    assert_eq!(vector.removes.lock().as_slice(), &["msg:-7:1"]);
}

fn sample_peer(id: i64, is_nsfw: bool) -> TgPeer {
    let now = chrono::Utc::now();
    TgPeer {
        id,
        username: Some(format!("preview_{}", id.unsigned_abs())),
        invite_hash: None,
        peer_type: "channel".into(),
        title: "Visibility Preview".into(),
        about: "preview fixture".into(),
        member_count: 100,
        online_count: 10,
        avg_views: 50.0,
        active_posters_ratio: 0.1,
        tgcred_score: 0.5,
        quality_score: 0.5,
        impersonation_risk: false,
        is_nsfw,
        simhash: 0,
        status: "indexed".into(),
        tier: "F".into(),
        tier_since: None,
        resident_account_id: None,
        last_crawled_msg_id: 1,
        last_message_at: Some(now),
        updated_at: now,
    }
}

#[tokio::test]
async fn detail_preview_uses_same_visibility_policy_as_search() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone())
        .await
        .expect("in-memory engine");
    let adult = sample_peer(-501, true);
    storage.upsert_peer(&adult).await.expect("seed peer");

    assert!(
        engine
            .build_peer_preview_for(-501, BotProfileMode::SafeIos)
            .await
            .is_err(),
        "SafeIos detail must hide adult subject"
    );
    let preview = engine
        .build_peer_preview_for(-501, BotProfileMode::FullAccess)
        .await
        .expect("FullAccess detail allowed with label");
    assert_eq!(preview.peer.id, -501);
}
