//! 管线测试（原 `pipeline.rs` 末尾的 `#[cfg(test)] mod tests`，按 §5.2 保持在文件末尾）。

use super::*;
use super::scoring::exploration_unit;
use super::slot::{debunch_page, tier_quotas};
use chrono::Utc;
use std::collections::HashSet;
use crate::simhash::hamming_distance;
use crate::simhash::compute_simhash;
use crate::tgcred::compute_tgcred_and_scam_risk;
use crate::video_vertical::{compute_media_fingerprint, extract_media_codes, SafetySentinel};

#[test]
fn test_media_code_bidirectional_extraction() {
    let codes = extract_media_codes("高清中字 ssni888 与 FC2 PPV 3192841 合集");
    assert!(codes.contains(&"SSNI-888".to_string()));
    assert!(codes.contains(&"SSNI888".to_string()));
    assert!(codes.contains(&"FC2-PPV-3192841".to_string()));
    assert!(codes.contains(&"FC23192841".to_string()));
}

#[test]
fn tier_quotas_follow_the_configured_base_and_ads_deduct_from_g_up() {
    assert_eq!(tier_quotas(10, 0, [4, 3, 2, 1]), [4, 3, 2, 1]);
    // 自定义配额不写死：整页按配置顺序取 D/E/F/G。
    assert_eq!(tier_quotas(10, 0, [1, 2, 3, 4]), [1, 2, 3, 4]);
    // 广告从低到高扣减：5 个广告先扣 G(4)，再扣 F(3) 的 1 个。
    assert_eq!(tier_quotas(10, 5, [1, 2, 3, 4]), [1, 2, 2, 0]);
    // 广告占满整页时自然位为 0（首页全广告不计算配额）。
    assert_eq!(tier_quotas(10, 10, [4, 3, 2, 1]), [0, 0, 0, 0]);
}

#[test]
fn test_safety_sentinel_blocks_csam_redlines() {
    assert!(SafetySentinel::check_text("正常成人高清无码中字合集").is_ok());
    assert!(SafetySentinel::check_text("出售儿童色情资源链接").is_err());
    assert!(SafetySentinel::check_text("反差少女萝莉白虎学生").is_err(), "minor term + sexual context");
    assert!(SafetySentinel::check_text("萝莉塔洋装穿搭分享").is_ok(), "minor-coded word alone is not blocked in content");
    assert!(SafetySentinel::check_query("萝莉").is_err(), "but it is refused as a search query");
    assert!(SafetySentinel::check_query("ssni888").is_ok());
    // Ordinary text must not trip the minor + sexual co-occurrence rule.
    assert!(SafetySentinel::check_text("儿童色彩画启蒙教程").is_ok());
    assert!(SafetySentinel::check_text("小学生黄冈数学试卷合集").is_ok());
    assert!(SafetySentinel::check_text("child travel tips for Essex").is_ok());
    assert!(SafetySentinel::needs_age_review("学生福利 食堂优惠").is_none());
}

#[test]
fn test_tgcred_demotes_and_flags_zombie_scam_impersonator() {
    let now = Utc::now();
    let peers = vec![
        TgPeer {
            id: 1,
            username: Some("alpha_lab".into()),
            invite_hash: None,
            peer_type: "channel".into(),
            title: "Web3 链上阿尔法研究院".into(),
            about: "".into(),
            member_count: 42_000,
            online_count: 0,
            avg_views: 15_000.0,
            active_posters_ratio: 0.0,
            tgcred_score: 0.15,
            impersonation_risk: false,
            is_nsfw: false,
            simhash: 0,
            status: "active".into(),
            tier: "E".to_string(),
            tier_since: Some(chrono::Utc::now()),
            quality_score: 0.5,
            resident_account_id: None,
            last_crawled_msg_id: 0,
            last_message_at: Some(now),
            updated_at: now,
        },
        TgPeer {
            id: 2,
            username: Some("rust_news".into()),
            invite_hash: None,
            peer_type: "channel".into(),
            title: "Rust 中文日报".into(),
            about: "".into(),
            member_count: 18_000,
            online_count: 0,
            avg_views: 6_000.0,
            active_posters_ratio: 0.0,
            tgcred_score: 0.15,
            impersonation_risk: false,
            is_nsfw: false,
            simhash: 0,
            status: "active".into(),
            tier: "E".to_string(),
            tier_since: Some(chrono::Utc::now()),
            quality_score: 0.5,
            resident_account_id: None,
            last_crawled_msg_id: 0,
            last_message_at: Some(now),
            updated_at: now,
        },
        // Fake scam clone with 85,000 zombie subscribers, 30 views, 0 inbound references!
        TgPeer {
            id: 999,
            username: Some("alpha_lab_vip88".into()),
            invite_hash: None,
            peer_type: "channel".into(),
            title: "Web3 链上阿尔法研究院【官方客服VIP】".into(),
            about: "".into(),
            member_count: 85_000,
            online_count: 0,
            avg_views: 30.0,
            active_posters_ratio: 0.0,
            tgcred_score: 0.15,
            impersonation_risk: false,
            is_nsfw: false,
            simhash: 0,
            status: "active".into(),
            tier: "E".to_string(),
            tier_since: Some(chrono::Utc::now()),
            quality_score: 0.5,
            resident_account_id: None,
            last_crawled_msg_id: 0,
            last_message_at: Some(now),
            updated_at: now,
        },
    ];

    // Peer 2 forwards Peer 1 (genuine endorsement)
    let edges = vec![GraphEdge {
        src_peer_id: 2,
        dst_peer_id: 1,
        edge_kind: EdgeKind::Forward,
        weight: 3.0,
    }];

    let out = compute_tgcred_and_scam_risk(&peers, &edges, 25, 0.85);
    let real = out.iter().find(|o| o.peer_id == 1).unwrap();
    let scam = out.iter().find(|o| o.peer_id == 999).unwrap();

    assert!(real.tgcred_score > 0.60);
    assert!(!real.impersonation_risk);
    assert!(scam.impersonation_risk, "zombie impersonator must be flagged");
    assert!(scam.tgcred_score < 0.10, "zombie impersonator must be heavily damped");
}

#[test]
fn test_media_fingerprint_catches_renamed_repost_videos() {
    let m1 = MediaMeta {
        duration_secs: Some(3612),
        file_size_bytes: Some(1_850_000_000),
        width: Some(1920),
        height: Some(1080),
        has_direct_media: true,
        ..Default::default()
    };
    let m2 = MediaMeta {
        duration_secs: Some(3613), // 1s encoding variance within bucket
        file_size_bytes: Some(1_852_000_000),
        width: Some(1920),
        height: Some(1080),
        has_direct_media: true,
        ..Default::default()
    };
    let fp1 = compute_media_fingerprint(DocKind::Video, &m1);
    let fp2 = compute_media_fingerprint(DocKind::Video, &m2);
    assert_ne!(fp1, 0);
    assert_eq!(fp1, fp2);

    let s1 = compute_simhash("今日重磅更新全网首发独家4K蓝光无码高清中文字幕正片合集第一弹直出秒播欢迎订阅频道 @matrix_01");
    let s2 = compute_simhash("今日重磅更新全网首发独家4K蓝光无码高清中文字幕正片合集第一弹直出秒播欢迎订阅频道 @matrix_02");
    assert!(hamming_distance(s1, s2) <= 3);
}

fn provider_test_doc(id: &str) -> IndexedDocument {
    IndexedDocument {
        doc_id: id.into(),
        doc_kind: DocKind::Post,
        peer_id: -1,
        peer_username: None,
        peer_title: String::new(),
        message_id: None,
        url: format!("https://t.me/test/{id}"),
        title: "test".into(),
        body: "test".into(),
        media_codes: vec![],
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
        reactions: 0,            impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: Utc::now(),
        indexed_at: Utc::now(),
    }
}

struct StaticSource {
    name: &'static str,
    doc_id: &'static str,
    delay_ms: u64,
    fail: bool,
}

#[async_trait::async_trait]
impl CandidateSource for StaticSource {
    fn source_name(&self) -> &'static str {
        self.name
    }
    async fn retrieve(
        &self,
        _query: &HydratedQuery,
        _request: &SearchRequest,
        _limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        if self.delay_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(self.delay_ms)).await;
        }
        if self.fail {
            return Err(SousouError::Internal("candidate source failed".into()));
        }
        Ok(vec![RecalledCandidate {
            document: provider_test_doc(self.doc_id),
            lexical_rank: Some(1),
            lexical_score: 1.0,
            vector_rank: None,
            vector_score: 0.0,
        }])
    }
}

fn test_split(
    split_id: &str,
    node: &str,
    generation: u64,
    state: &str,
    tags: &[&str],
    time_range: Option<(u64, u64)>,
) -> IndexSplit {
    IndexSplit {
        split_id: split_id.into(),
        index_name: LEXICAL_INDEX_NAME.into(),
        doc_mapping_version: LEXICAL_MAPPING_VERSION,
        uri: format!("ram://{node}/{split_id}"),
        state: state.into(),
        generation,
        doc_count: 1,
        created_at: Utc::now(),
        time_range,
        tags: tags.iter().map(|s| s.to_string()).collect(),
        maturity: "published".into(),
        source_id: None,
        node_id: Some(node.into()),
        shard_id: None,
        delete_opstamp: Some(generation),
        num_merge_ops: 0,
        doc_mapping_uid: format!("sousou_lexical:v{LEXICAL_MAPPING_VERSION}"),
    }
}

struct RemoteStub {
    doc_id: &'static str,
    fail: bool,
    calls: std::sync::Mutex<Vec<(String, String, u64, u64, usize)>>,
}

#[async_trait::async_trait]
impl RemoteLeafClient for RemoteStub {
    async fn retrieve(
        &self,
        leaf: &RemoteLeafRequest,
        _query: &HydratedQuery,
        _request: &SearchRequest,
        limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        self.calls.lock().unwrap().push((
            leaf.split_id.clone(),
            leaf.node_id.clone(),
            leaf.generation,
            leaf.snapshot_generation,
            limit,
        ));
        if self.fail {
            return Err(SousouError::Internal("remote leaf failed".into()));
        }
        Ok(vec![RecalledCandidate {
            document: provider_test_doc(self.doc_id),
            lexical_rank: Some(1),
            lexical_score: 2.0,
            vector_rank: None,
            vector_score: 0.0,
        }])
    }
}

#[test]
fn catalog_plan_prunes_metadata_and_splits_budget_across_leaves() {
    let splits = vec![
        test_split(
            "sousou_lexical:00000003",
            "node-0",
            3,
            "published",
            &["post"],
            Some((10, 40)),
        ),
        test_split(
            "sousou_lexical:00000005",
            "node-1",
            5,
            "published",
            &["post"],
            Some((30, 50)),
        ),
        test_split(
            "sousou_lexical:00000004",
            "node-2",
            4,
            "published",
            &["channel"],
            Some((30, 50)),
        ),
        test_split(
            "sousou_lexical:00000009",
            "node-3",
            9,
            "retired",
            &["post"],
            Some((30, 50)),
        ),
    ];
    let filter = SplitPruneFilter {
        time_from: Some(25),
        time_to: Some(35),
        required_tags: vec!["post".into()],
        source_id: None,
        node_id: None,
        doc_mapping_version: Some(LEXICAL_MAPPING_VERSION),
    };
    let provider = CandidateProvider::new(Vec::new(), 100);
    let pinned = provider.pin();
    let plan = pinned.build_catalog_plan(&splits, &filter, 11);
    assert_eq!(plan.candidate_splits.len(), 2, "only matching published splits survive");
    assert_eq!(plan.pruned_splits, 2);
    assert_eq!(plan.per_leaf_limit, 6, "ceil(11 / 2) budget per leaf");
    assert_eq!(plan.snapshot_generation, 5);
    assert!(plan
        .candidate_leaves
        .contains(&"node-0/sousou_lexical:00000003".to_string()));
    assert!(plan
        .candidate_leaves
        .contains(&"node-1/sousou_lexical:00000005".to_string()));

    let all_pruned = pinned.build_catalog_plan(
        &splits,
        &SplitPruneFilter {
            required_tags: vec!["audio".into()],
            doc_mapping_version: Some(LEXICAL_MAPPING_VERSION),
            ..Default::default()
        },
        10,
    );
    assert!(all_pruned.candidate_splits.is_empty());
    assert!(all_pruned.candidate_leaves.is_empty());
    assert_eq!(all_pruned.pruned_splits, 4);
    assert_eq!(all_pruned.per_leaf_limit, 10);

    // 缺失元数据的老 split 必须保守保留，不能误剪造成漏召回。
    let legacy = test_split(
        "legacy",
        "node-9",
        1,
        "published",
        &[],
        None,
    );
    assert!(legacy.matches_prune(&filter));
}

#[test]
fn split_prune_filter_reads_existing_search_facets_only() {
    let mut req = SearchRequest::default();
    req.category_filter = Some(DocKind::Video);
    let f = SplitPruneFilter::from_search_request(&req);
    assert_eq!(f.required_tags, vec!["video".to_string()]);
    assert_eq!(f.doc_mapping_version, Some(LEXICAL_MAPPING_VERSION));

    req.category_filter = None;
    req.facets.insert("kind".into(), "audio".into());
    let f = SplitPruneFilter::from_search_request(&req);
    assert_eq!(f.required_tags, vec!["audio".to_string()]);

    req.facets.clear();
    req.branch_filter = Some("bot".into());
    let f = SplitPruneFilter::from_search_request(&req);
    assert_eq!(f.required_tags, vec!["bot".to_string()]);

    req.branch_filter = Some("content".into());
    let f = SplitPruneFilter::from_search_request(&req);
    assert!(f.required_tags.is_empty(), "content covers multiple doc kinds");
}

#[tokio::test]
async fn remote_leaf_stub_merges_partial_top_k_with_local_leaf_and_auxiliary() {
    let provider = CandidateProvider::new(
        vec![
            Arc::new(StaticSource {
                name: "tantivy_earlybird_lexical",
                doc_id: "d1",
                delay_ms: 0,
                fail: false,
            }),
            Arc::new(StaticSource {
                name: "qdrant_twhin_semantic",
                doc_id: "d3",
                delay_ms: 0,
                fail: false,
            }),
        ],
        1000,
    );
    let pinned = provider.pin();
    let splits = vec![
        test_split(
            "sousou_lexical:00000001",
            "node-0",
            1,
            "published",
            &["post"],
            Some((1, 2)),
        ),
        test_split(
            "sousou_lexical:00000002",
            "node-1",
            2,
            "published",
            &["post"],
            Some((1, 2)),
        ),
    ];
    let plan = pinned.build_catalog_plan(
        &splits,
        &SplitPruneFilter {
            required_tags: vec!["post".into()],
            doc_mapping_version: Some(LEXICAL_MAPPING_VERSION),
            ..Default::default()
        },
        10,
    );
    assert_eq!(plan.per_leaf_limit, 5);
    let stub = RemoteStub {
        doc_id: "d2",
        fail: false,
        calls: std::sync::Mutex::new(Vec::new()),
    };
    let hydrated = HydratedQuery::default();
    let request = SearchRequest::default();
    let pool_before = remote_leaf_pool_metrics().acquired_total;
    let (merged, ok_sources) = pinned
        .gather_catalog_with_plan(&hydrated, &request, &plan, "node-0", Some(&stub), true)
        .await;
    let pool_after = remote_leaf_pool_metrics().acquired_total;
    assert!(pool_after > pool_before, "remote leaf call must use its resource pool");
    assert_eq!(ok_sources, 3, "local lexical + remote leaf + local auxiliary");
    assert!(merged.contains_key("d1"));
    assert!(merged.contains_key("d2"));
    assert!(merged.contains_key("d3"));
    let calls = stub.calls.lock().unwrap();
    assert_eq!(
        calls.as_slice(),
        &[(
            "sousou_lexical:00000002".to_string(),
            "node-1".to_string(),
            2,
            2,
            5
        )]
    );
}

#[tokio::test]
async fn remote_leaf_failure_is_fail_open() {
    let provider = CandidateProvider::new(
        vec![Arc::new(StaticSource {
            name: "tantivy_earlybird_lexical",
            doc_id: "d1",
            delay_ms: 0,
            fail: false,
        })],
        1000,
    );
    let pinned = provider.pin();
    let splits = vec![
        test_split(
            "sousou_lexical:00000001",
            "node-0",
            1,
            "published",
            &["post"],
            Some((1, 2)),
        ),
        test_split(
            "sousou_lexical:00000002",
            "node-1",
            2,
            "published",
            &["post"],
            Some((1, 2)),
        ),
    ];
    let plan = pinned.build_catalog_plan(
        &splits,
        &SplitPruneFilter {
            required_tags: vec!["post".into()],
            doc_mapping_version: Some(LEXICAL_MAPPING_VERSION),
            ..Default::default()
        },
        10,
    );
    let stub = RemoteStub {
        doc_id: "d2",
        fail: true,
        calls: std::sync::Mutex::new(Vec::new()),
    };
    let (merged, ok_sources) = pinned
        .gather_catalog_with_plan(
            &HydratedQuery::default(),
            &SearchRequest::default(),
            &plan,
            "node-0",
            Some(&stub),
            false,
        )
        .await;
    assert_eq!(ok_sources, 1, "remote failure must not drop local leaf");
    assert!(merged.contains_key("d1"));
    assert!(!merged.contains_key("d2"));
}

#[tokio::test]
async fn candidate_provider_fails_open_on_error_and_timeout() {
    let provider = CandidateProvider::new(
        vec![
            Arc::new(StaticSource { name: "ok", doc_id: "d1", delay_ms: 0, fail: false }),
            Arc::new(StaticSource { name: "err", doc_id: "d2", delay_ms: 0, fail: true }),
            Arc::new(StaticSource { name: "slow", doc_id: "d3", delay_ms: 300, fail: false }),
        ],
        20,
    );
    let hydrated = HydratedQuery::default();
    let request = SearchRequest::default();
    let (merged, ok_sources) = provider.gather(&hydrated, &request, 10).await;
    assert_eq!(ok_sources, 1, "error + timeout sources fail open");
    assert_eq!(merged.len(), 1);
    assert!(merged.contains_key("d1"));
    assert!(!merged.contains_key("d2") && !merged.contains_key("d3"));
}

struct SlowSideEffect;

#[async_trait::async_trait]
impl SideEffectPort for SlowSideEffect {
    #[allow(clippy::too_many_arguments)]
    async fn emit(
        &self,
        _storage: &dyn StorageRepository,
        _req: &SearchRequest,
        _page: usize,
        _page_hits: &[RankedHit],
        _top_ad: Option<&SponsoredSlot>,
        _button_sponsor: Option<&SponsoredSlot>,
        _precomputed_ranked_ads: Option<&[RankedAdSlot]>,
        _total_candidates: usize,
        _latency_ms: u64,
    ) -> SideEffectOutcome {
        tokio::time::sleep(Duration::from_millis(200)).await;
        SideEffectOutcome::default()
    }
}

#[tokio::test]
async fn side_effect_timeout_does_not_block_search_response() {
    let storage: Arc<dyn StorageRepository> =
        Arc::new(sousou_storage::MemoryStorage::new());
    let weights = Arc::new(parking_lot::RwLock::new(RankingWeights::default()));
    let config = ProductPipelineConfig {
        side_effect_timeout_ms: 20,
        ..Default::default()
    };
    let pipeline = HomeMixerPipeline::with_config(
        storage,
        None,
        Vec::new(),
        weights,
        config,
    )
    .with_side_effects(Arc::new(SlowSideEffect));
    let started = Instant::now();
    let (resp, metrics) = pipeline
        .execute_with_metrics(SearchRequest {
            raw_query: "timeout".into(),
            page_size: 10,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(metrics.side_effect_timed_out);
    assert_eq!(metrics.report.surface, ProductSurface::Search);
    assert!(metrics.report.stages.iter().any(|s| s.stage == "slot"));
    assert!(
        started.elapsed() < Duration::from_millis(150),
        "side effect timeout must not block response: {:?}",
        started.elapsed()
    );
    assert!(resp.hits.is_empty());
}

#[tokio::test]
async fn runtime_metrics_expose_query_cost_and_resource_pools() {
    let storage: Arc<dyn StorageRepository> =
        Arc::new(sousou_storage::MemoryStorage::new());
    let weights = Arc::new(parking_lot::RwLock::new(RankingWeights::default()));
    let pipeline = HomeMixerPipeline::new(storage, None, Vec::new(), weights);
    let resp = pipeline
        .execute(SearchRequest {
            raw_query: "resource pool".into(),
            page_size: 10,
            record_search_log: false,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(resp.hits.is_empty());
    let runtime = pipeline.runtime_metrics();
    assert_eq!(runtime.queries_total, 1);
    assert!(runtime.quality_factor > 0.0);
    assert!(runtime.embedding_pool.limit > 0);
    assert!(runtime.remote_leaf_pool.limit > 0);
    let cost = runtime.last_query_cost.expect("query cost is recorded");
    assert_eq!(cost.page_size, 10);
    assert!(cost.estimated_units > 0);
    assert!(cost.effective_recall <= cost.base_recall);
}
#[test]
fn debunch_spreads_adjacent_same_peer_hits_inside_a_page() {
    let mk = |id: &str| RankedHit {
        document: provider_test_doc(id),
        peer_tgcred: 0.5,
        peer_member_count: 100,
        impersonation_warning: false,
        is_short_preview_clip: false,
        folded_similar_count: 0,
        score: 1.0,
        breakdown: None,
    };
    let mut page = vec![mk("a"), mk("b"), mk("c"), mk("d"), mk("e")];
    for (i, item) in page.iter_mut().enumerate() {
        item.document.peer_id = [1, 1, 2, 2, 3][i];
    }
    debunch_page(&mut page);
    for pair in page.windows(2) {
        assert_ne!(
            pair[0].document.peer_id, pair[1].document.peer_id,
            "same-peer results must not stay adjacent after debunch"
        );
    }
}

#[test]
fn exploration_unit_is_deterministic_and_bounded() {
    let a = exploration_unit(42, "doc-a");
    assert_eq!(a, exploration_unit(42, "doc-a"));
    assert!((0.0..1.0).contains(&a));
    assert_ne!(a, exploration_unit(43, "doc-a"));
}

#[tokio::test]
async fn scoring_applies_seen_fatigue_penalty() {
    let storage: Arc<dyn StorageRepository> =
        Arc::new(sousou_storage::MemoryStorage::new());
    let weights = RankingWeights::default();
    let config = ProductPipelineConfig {
        exploration_ratio: 0.0,
        ..Default::default()
    };
    let hydrated = HydratedQuery {
        raw_query: "seen".into(),
        normalized_text: "seen".into(),
        ..Default::default()
    };
    let req = SearchRequest {
        raw_query: "seen".into(),
        tg_user_id: Some(42),
        record_search_log: false,
        ..Default::default()
    };
    let candidate = |id: &str| RecalledCandidate {
        document: provider_test_doc(id),
        lexical_rank: Some(0),
        lexical_score: 1.0,
        vector_rank: None,
        vector_score: 0.0,
    };
    let mut features = FeatureBundle {
        peers: HashMap::new(),
        blacklisted: HashSet::new(),
        hidden_docs: HashSet::new(),
        seen_doc_ids: HashSet::new(),
        seen_peer_ids: HashSet::new(),
    };
    features.seen_doc_ids.insert("seen-doc".into());
    let scored = ScoringPolicy::rank(
        storage.as_ref(),
        &weights,
        &req,
        &hydrated,
        &features,
        vec![candidate("seen-doc"), candidate("fresh-doc")],
        &config,
        &[],
    )
    .await;
    let score = |id: &str| {
        scored
            .scored_hits
            .iter()
            .find(|h| h.document.doc_id == id)
            .map(|h| h.score)
            .unwrap()
    };
    assert!(
        score("seen-doc") < score("fresh-doc"),
        "seen content should be demoted: seen={} fresh={}",
        score("seen-doc"),
        score("fresh-doc")
    );
}
struct FixedCandidates(Vec<RecalledCandidate>);

#[async_trait::async_trait]
impl CandidateSource for FixedCandidates {
    fn source_name(&self) -> &'static str {
        "fixed_test_source"
    }
    async fn retrieve(
        &self,
        _query: &HydratedQuery,
        _request: &SearchRequest,
        _limit: usize,
    ) -> Result<Vec<RecalledCandidate>> {
        Ok(self.0.clone())
    }
}

struct BoostBRescorer;

#[async_trait::async_trait]
impl Rescorer for BoostBRescorer {
    async fn rescore(&self, _ctx: &RescoreContext<'_>, hit: &mut RankedHit) {
        if hit.document.doc_id == "b" {
            hit.score += 100.0;
        }
    }
}

struct DropSimilarlyNamed;

impl DiversityPolicy for DropSimilarlyNamed {
    fn duplicate_of(
        &self,
        _candidate: &RankedHit,
        selected: &[RankedHit],
        _weights: &RankingWeights,
    ) -> Option<usize> {
        if selected.is_empty() { None } else { Some(0) }
    }
    fn reorder_page(&self, _page: &mut Vec<RankedHit>) {}
}

struct MarkBSeenHydrator;

#[async_trait::async_trait]
impl FeatureHydrator for MarkBSeenHydrator {
    async fn hydrate(
        &self,
        _storage: &dyn StorageRepository,
        _merged: &HashMap<String, RecalledCandidate>,
        _tg_user_id: Option<i64>,
    ) -> FeatureBundle {
        let mut features = FeatureBundle::default();
        features.seen_doc_ids.insert("b".into());
        features
    }
}

fn pipeline_candidate(id: &str, peer_id: i64, score: f64) -> RecalledCandidate {
    let mut document = provider_test_doc(id);
    document.peer_id = peer_id;
    document.title = format!("title {id}");
    document.body = format!("body {id}");
    RecalledCandidate {
        document,
        lexical_rank: Some(0),
        lexical_score: score,
        vector_rank: None,
        vector_score: 0.0,
    }
}

#[tokio::test]
async fn pluggable_rescorer_diversity_and_feature_hydrator_keep_default_golden() {
    let storage: Arc<dyn StorageRepository> =
        Arc::new(sousou_storage::MemoryStorage::new());
    let weights = Arc::new(parking_lot::RwLock::new(RankingWeights::default()));
    let req = SearchRequest {
        raw_query: "pluggable".into(),
        page_size: 10,
        record_search_log: false,
        ..Default::default()
    };
    let cands = || {
        vec![
            pipeline_candidate("a", -1, 1.0),
            pipeline_candidate("b", -2, 1.0),
        ]
    };

    // 默认：无 rescorer / 默认 diversity -> doc_id tie-break 为 a,b。
    let base = HomeMixerPipeline::new(
        storage.clone(),
        None,
        vec![Arc::new(FixedCandidates(cands()))],
        weights.clone(),
    );
    let base_ids: Vec<String> = base
        .execute(req.clone())
        .await
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.document.doc_id)
        .collect();
    assert_eq!(base_ids, vec!["a".to_string(), "b".to_string()]);

    // Rescorer 端口：boosting b 后顺序变为 b,a。
    let rescored = HomeMixerPipeline::new(
        storage.clone(),
        None,
        vec![Arc::new(FixedCandidates(cands()))],
        weights.clone(),
    )
    .with_rescorer(Arc::new(BoostBRescorer));
    let rescored_ids: Vec<String> = rescored
        .execute(req.clone())
        .await
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.document.doc_id)
        .collect();
    assert_eq!(rescored_ids, vec!["b".to_string(), "a".to_string()]);

    // DiversityPolicy 端口：自定义策略把第二条折叠到第一条。
    let deduped = HomeMixerPipeline::new(
        storage.clone(),
        None,
        vec![Arc::new(FixedCandidates(cands()))],
        weights.clone(),
    )
    .with_diversity_policy(Arc::new(DropSimilarlyNamed));
    let dedup_resp = deduped.execute(req.clone()).await.unwrap();
    assert_eq!(dedup_resp.hits.len(), 1);
    assert_eq!(dedup_resp.hits[0].folded_similar_count, 1);

    // FeatureHydrator 端口：把 b 标为已看后，b 的分数下降，a 反超。
    let scored_cands = vec![
        pipeline_candidate("a", -1, 1.0),
        pipeline_candidate("b", -2, 1.5),
    ];
    let base_scored = HomeMixerPipeline::new(
        storage.clone(),
        None,
        vec![Arc::new(FixedCandidates(scored_cands.clone()))],
        weights.clone(),
    );
    let base_order: Vec<String> = base_scored
        .execute(req.clone())
        .await
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.document.doc_id)
        .collect();
    assert_eq!(base_order, vec!["b".to_string(), "a".to_string()]);

    let hydrated = HomeMixerPipeline::new(
        storage,
        None,
        vec![Arc::new(FixedCandidates(scored_cands))],
        weights,
    )
    .with_feature_hydrator(Arc::new(MarkBSeenHydrator));
    let hydrated_order: Vec<String> = hydrated
        .execute(req)
        .await
        .unwrap()
        .hits
        .into_iter()
        .map(|h| h.document.doc_id)
        .collect();
    assert_eq!(
        hydrated_order,
        vec!["a".to_string(), "b".to_string()],
        "custom feature hydrator must feed into scoring"
    );
}
