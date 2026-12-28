//! scheduler 契约测试：拆分 `process()` 之后的行为护栏。
//!
//! 覆盖：
//! - 受理路径（admin 人工确认）→ 首屏入库、checkpoint 提交、可搜；
//! - 待审核路径（rules 无 AI）→ 不进索引、只回写 checkpoint；
//! - 黑名单路径 → fetch 之前就 Rejected；
//! - 体积门禁（非 explicit + 太小）→ TooSmall 拒绝；
//! - 别名（primary_username）→ 回收 peer 并入队归一任务。

use async_trait::async_trait;
use chrono::Utc;
use sousou_core::*;
use sousou_crawler::web_mirror::{AccountKind, WebMirrorCrawlOutput, deterministic_peer_id};
use sousou_crawler::{
    FetchAdapter, FetchChannel, FetchInput, FetchOutput, FetchRegistry, SubjectFetchMode,
    ThreeChannelCrawler,
};
use sousou_index::SearchEngine;
use sousou_storage::MemoryStorage;
use std::sync::{Arc, Mutex};

fn doc(peer_id: i64, msg_id: i64) -> IndexedDocument {
    IndexedDocument {
        doc_id: format!("msg:{peer_id}:{msg_id}"),
        doc_kind: DocKind::Post,
        peer_id,
        peer_username: Some("sched_chan".into()),
        peer_title: "调度频道".into(),
        message_id: Some(msg_id),
        url: format!("https://t.me/sched_chan/{msg_id}"),
        title: format!("帖子 {msg_id}"),
        body: format!(
            "今日资讯更新 {msg_id}：城市天气与交通提示，内容为中文日常资讯报道，足够长以避免低质噪音判定。"
        ),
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

/// 一个普通中文资讯频道首屏（能过规则初筛）。
fn channel_output(
    peer_id: i64,
    members: i32,
    primary_username: Option<&str>,
) -> WebMirrorCrawlOutput {
    let documents: Vec<IndexedDocument> = (1..=3).map(|id| doc(peer_id, id)).collect();
    WebMirrorCrawlOutput {
        kind: AccountKind::Channel,
        primary_username: primary_username.map(str::to_string),
        peer: TgPeer {
            id: peer_id,
            username: Some("sched_chan".into()),
            invite_hash: None,
            peer_type: "channel".into(),
            title: "调度频道".into(),
            about: "中文资讯频道，分享日常新闻与交通天气信息".into(),
            member_count: members,
            online_count: 100,
            avg_views: 120.0,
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
            last_crawled_msg_id: 3,
            last_message_at: Some(Utc::now()),
            updated_at: Utc::now(),
        },
        documents,
        forward_usernames: Vec::new(),
        snowball_targets: Vec::new(),
        history_complete: true,
    }
}

/// 脚本化 WebMirror 适配器：只回放首屏。
struct ScriptedMirror {
    peer_id: i64,
    members: i32,
    primary_username: Option<String>,
    calls: Mutex<Vec<String>>,
}

#[async_trait]
impl FetchAdapter for ScriptedMirror {
    fn channel(&self) -> FetchChannel {
        FetchChannel::WebMirror
    }

    async fn fetch(&self, input: FetchInput) -> Result<FetchOutput> {
        match input {
            FetchInput::PublicSubject {
                mode: SubjectFetchMode::FirstPage,
                ..
            } => {
                self.calls.lock().unwrap().push("first_page".into());
                Ok(FetchOutput::Subject(channel_output(
                    self.peer_id,
                    self.members,
                    self.primary_username.as_deref(),
                )))
            }
            other => Err(SousouError::Config(format!(
                "scripted mirror got unexpected input: {:?}",
                other.channel()
            ))),
        }
    }
}

fn base_config() -> AppConfig {
    let mut config = AppConfig::from_env();
    config.database_url = None;
    config.bot_endpoints.clear();
    config.crawler_max_history_messages = 100;
    config
}

struct Fixture {
    storage: Arc<MemoryStorage>,
    engine: Arc<SearchEngine>,
    crawler: Arc<ThreeChannelCrawler>,
    mirror: Arc<ScriptedMirror>,
}

async fn fixture(peer_id: i64, members: i32, primary: Option<&str>) -> Fixture {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let mut crawler = ThreeChannelCrawler::new(&base_config(), engine.clone()).await;
    let mirror = Arc::new(ScriptedMirror {
        peer_id,
        members,
        primary_username: primary.map(str::to_string),
        calls: Mutex::new(Vec::new()),
    });
    let mut registry = FetchRegistry::new();
    registry.register(mirror.clone());
    Arc::get_mut(&mut crawler).expect("unique crawler").set_fetch_registry(registry);
    Fixture {
        storage,
        engine,
        crawler,
        mirror,
    }
}

fn task(target: &str, source: &str, stage: &str) -> CrawlTask {
    CrawlTask {
        target: target.into(),
        source: CrawlSource::from_code(source),
        priority: 90,
        submitted_by: None,
        stage: stage.into(),
        meta: Default::default(),
    }
}

async fn approve_as_admin(storage: &MemoryStorage, peer_id: i64) {
    storage
        .record_peer_review(&PeerReview {
            peer_id,
            verdict: "accept".into(),
            reason_code: String::new(),
            source: "admin".into(),
            note: "test approved".into(),
            reviewed_at: Utc::now(),
        })
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn admin_accept_indexes_first_page_and_commits_checkpoint() {
    let peer_id = deterministic_peer_id("sched_chan");
    let fx = fixture(peer_id, 5000, None).await;
    approve_as_admin(&fx.storage, peer_id).await;

    let n = fx
        .crawler
        .crawl(&task("@sched_chan", "admin", "shallow"))
        .await
        .unwrap();
    assert_eq!(n, 4, "3 docs + 1 peer = 4 items indexed");

    let cp = fx
        .storage
        .get_crawl_checkpoint("@sched_chan")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        cp.newest_cursor, 3,
        "checkpoint committed by the publish port"
    );

    let hits = fx
        .engine
        .search(SearchRequest {
            raw_query: "今日资讯".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(
        !hits.hits.is_empty(),
        "first page docs are searchable after approval"
    );
    let peer = fx.storage.get_peer(peer_id).await.unwrap().unwrap();
    assert_eq!(peer.status, PEER_STATUS_INDEXED);
    assert_eq!(peer.tier, "G", "admin shallow approval yields tier G");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rules_only_accept_holds_for_human_without_publishing_docs() {
    let peer_id = deterministic_peer_id("sched_chan");
    let fx = fixture(peer_id, 5000, None).await;

    let n = fx
        .crawler
        .crawl(&task("@sched_chan", "seed", "shallow"))
        .await
        .unwrap();
    assert_eq!(n, 0, "held subject publishes nothing");

    let peer = fx.storage.get_peer(peer_id).await.unwrap().unwrap();
    assert_eq!(peer.status, PEER_STATUS_HIDDEN, "held peer stays hidden");
    assert!(peer.tier.is_empty(), "no tier assigned while held");
    let ids = fx.storage.list_peer_document_ids(peer_id).await.unwrap();
    assert!(
        ids.iter().all(|id| !id.starts_with("msg:")),
        "no post docs indexed while held (only the peer card may exist): {ids:?}"
    );
    let cp = fx
        .storage
        .get_crawl_checkpoint("@sched_chan")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        cp.newest_cursor, 3,
        "checkpoint still advanced for held subject"
    );

    let hits = fx
        .engine
        .search(SearchRequest {
            raw_query: "今日资讯".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(hits.hits.is_empty(), "held docs must not be searchable");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn blacklisted_peer_is_rejected_before_any_fetch() {
    let peer_id = deterministic_peer_id("sched_chan");
    let fx = fixture(peer_id, 5000, None).await;
    fx.storage
        .upsert_peer(&TgPeer {
            id: peer_id,
            username: Some("sched_chan".into()),
            invite_hash: None,
            peer_type: "channel".into(),
            title: "调度频道".into(),
            about: String::new(),
            member_count: 5000,
            online_count: 0,
            avg_views: 0.0,
            active_posters_ratio: 0.0,
            tgcred_score: 0.0,
            quality_score: 0.0,
            impersonation_risk: false,
            is_nsfw: false,
            simhash: 0,
            status: PEER_STATUS_HIDDEN.into(),
            tier: String::new(),
            tier_since: None,
            resident_account_id: None,
            last_crawled_msg_id: 0,
            last_message_at: None,
            updated_at: Utc::now(),
        })
        .await
        .unwrap();

    let err = fx
        .crawler
        .crawl(&task("@sched_chan", "admin", "shallow"))
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("blacklisted"),
        "rejected before fetching: {err}"
    );
    assert!(
        fx.mirror.calls.lock().unwrap().is_empty(),
        "no fetch attempted for a taken-down peer"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn auto_discovered_tiny_peer_is_rejected_by_size_gate() {
    let peer_id = deterministic_peer_id("sched_chan");
    let fx = fixture(peer_id, 10, None).await;

    // 自动发现来源（seed 非 explicit）+ 10 人 < 默认 100：TooSmall 拒绝。
    let err = fx
        .crawler
        .crawl(&task("@sched_chan", "seed", "shallow"))
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("too_small"),
        "size gate rejects tiny peer: {err}"
    );
    assert!(
        fx.storage
            .list_peer_document_ids(peer_id)
            .await
            .unwrap()
            .is_empty(),
        "tiny peer was not indexed"
    );
    assert!(
        fx.storage.get_peer(peer_id).await.unwrap().is_none(),
        "no peer row created"
    );

    let rejected = fx.storage.get_peer_review(peer_id).await.unwrap().unwrap();
    assert_eq!(rejected.verdict, "reject");
    assert_eq!(rejected.source, "rules");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn alias_handle_is_retired_and_requeued_under_primary() {
    let peer_id = deterministic_peer_id("sched_chan");
    let fx = fixture(peer_id, 5000, Some("primary_chan")).await;

    let err = fx
        .crawler
        .crawl(&task("@sched_chan", "admin", "shallow"))
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("alias_of:@primary_chan"),
        "alias rejected: {err}"
    );
    assert!(
        fx.storage.get_peer(peer_id).await.unwrap().is_none(),
        "alias peer is not stored"
    );

    let queued = fx
        .storage
        .claim_crawl_task_for_node("probe-node", 60)
        .await
        .unwrap();
    let (_lease, task) = queued.expect("primary alias target was enqueued");
    assert_eq!(task.target, "@primary_chan");
}
