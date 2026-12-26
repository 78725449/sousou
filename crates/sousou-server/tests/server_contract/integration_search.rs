use sousou_core::*;
use sousou_index::{seed::seed_demo_ecosystem, SearchEngine};
use sousou_storage::MemoryStorage;
use std::sync::Arc;
async fn drain_side_effects(storage: &MemoryStorage) {
    let _ = sousou_core::side_effect::process_due_side_effect_jobs(storage, "test-side-effects", 64)
        .await
        .unwrap();
}

async fn h_storage_tier(storage: &MemoryStorage, peer_id: i64) -> String {
    storage.get_peer(peer_id).await.unwrap().unwrap().tier
}

#[tokio::test]
async fn test_end_to_end_video_vertical_anti_bait_scam_and_monetization() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    seed_demo_ecosystem(&engine).await.unwrap();

    // 1. Search by unhyphenated lowercase code `ssni888` on FullAccess bot:
    //    - Genuine 2-hour 1080P subtitled direct video (`msg:2001:888`) MUST beat the 38s VIP bait clip (`msg:2002:44`)!
    //    - Mirror repost (`msg:2003:102`) with rewritten title MUST be folded into `msg:2001:888` via MediaContentHash!
    let video_resp = engine
        .search(SearchRequest {
            raw_query: "ssni888".into(),
            bot_profile: BotProfileMode::FullAccess,
            explain: true,
            ..Default::default()
        })
        .await
        .unwrap();

    assert!(!video_resp.hits.is_empty());
    let top_hit = &video_resp.hits[0];
    assert_eq!(top_hit.document.doc_id, "msg:2001:888");
    assert_eq!(
        top_hit.folded_similar_count, 1,
        "renamed mirror repost of identical video file must be folded"
    );

    // Ensure the 38s VIP lure clip received bait_clip_penalty and ranked lower
    let bait_hit = video_resp
        .hits
        .iter()
        .find(|h| h.document.doc_id == "msg:2002:44")
        .expect("bait clip should still exist below genuine full movie");
    assert!(bait_hit.breakdown.as_ref().unwrap().bait_clip_penalty > 0.30);
    assert!(top_hit.score > bait_hit.score);

    // 2. LongForm15m (`>15m`) quick filter must completely eliminate the 38s preview clip!
    let long_only = engine
        .search(SearchRequest {
            raw_query: "ssni888".into(),
            category_filter: Some(DocKind::Video),
            video_filter: VideoSubFilter::LongForm15m,
            bot_profile: BotProfileMode::FullAccess,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(long_only.hits.iter().all(|h| h.document.doc_id != "msg:2002:44"));

    // 3. Safe-iOS bot mode must shield explicit NSFW results to prevent Apple App Store restriction!
    let ios_safe_resp = engine
        .search(SearchRequest {
            raw_query: "ssni888".into(),
            bot_profile: BotProfileMode::SafeIos,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(ios_safe_resp.safe_ios_filtered_count >= 2);
    assert!(ios_safe_resp.hits.iter().all(|h| !h.document.is_nsfw));

    // 4. Web3 query: Genuine high-TGCred channel (`peer:1001`) beats 89k-zombie scam clone (`peer:1999`),
    //    scam clone carries `impersonation_warning = true`, AND Keyword Auction Top Ad fires!
    let web3_resp = engine
        .search(SearchRequest {
            raw_query: "Web3 链上阿尔法".into(),
            bot_profile: BotProfileMode::FullAccess,
            explain: true,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(web3_resp.top_ad.is_some(), "keyword auction top ad should match");
    let real_pos = web3_resp
        .hits
        .iter()
        .position(|h| h.document.peer_id == 1001)
        .unwrap();
    let scam_pos = web3_resp
        .hits
        .iter()
        .position(|h| h.document.peer_id == 1999)
        .unwrap();
    assert!(real_pos < scam_pos, "genuine TGCred authority must outrank zombie scam clone");
    assert!(web3_resp.hits[scam_pos].impersonation_warning);

    // 5. Group Owner Viral Flywheel + 1:1 Ad Balance Internal Swap
    storage
        .upsert_group_settings(&GroupSettings {
            chat_id: -100888,
            chat_title: "量化交流群".into(),
            chat_username: Some("quant_chat".into()),
            owner_tg_uid: 777_001,
            trigger_mode: "prefix".into(),
            auto_delete_secs: 60,
            allow_public_index: true,
            safe_mode: false,
            ..Default::default()
        })
        .await
        .unwrap();

    let resp = engine
        .search(SearchRequest {
            raw_query: "Rust 量化".into(),
            tg_user_id: Some(999_002),
            source_group_id: Some(-100888),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(!resp.hits.is_empty());
    // 群搜索分成是日结（由 search_tasks 聚合），不在搜索热路径里直接加钱。
    assert_eq!(storage.get_wallet(777_001).await.unwrap().earning_balance_cents, 0);
    let now = chrono::Utc::now();
    storage
        .create_search_task(&SearchTask {
            query_token: "uv-settlement-test".into(),
            entry_kind: "own_search_group".into(),
            bot_username: "test_bot".into(),
            chat_id: -100888,
            source_group_id: Some(-100888),
            tg_user_id: Some(999_002),
            keyword: "Rust 量化".into(),
            status: "done".into(),
            result_count: 1,
            created_at: Some(now),
            ..Default::default()
        })
        .await
        .unwrap();
    let summary = settle_earnings_day(
        storage.as_ref(),
        &EarningRules::default(),
        beijing_day(now),
    )
    .await
    .unwrap();
    assert_eq!(summary.group_uv_credited, 1);
    let owner_wallet = storage.get_wallet(777_001).await.unwrap();
    assert_eq!(owner_wallet.earning_balance_cents, 2);
    let swapped = storage.swap_earning_to_ad_balance(777_001, 2).await.unwrap();
    assert_eq!(swapped.earning_balance_cents, 0);
    assert_eq!(swapped.ad_balance_cents, 2);
}

#[tokio::test]
async fn unrelated_documents_are_not_padded_into_results() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let mk_peer = |id: i64, uname: &str, title: &str, about: &str| TgPeer {
        id,
        username: Some(uname.into()),
        invite_hash: None,
        peer_type: "channel".into(),
        title: title.into(),
        about: about.into(),
        member_count: 50_000,
        online_count: 0,
        avg_views: 20_000.0,
        active_posters_ratio: 0.0,
        tgcred_score: 0.9, // high authority must not drag unrelated channels in
        impersonation_risk: false,
        is_nsfw: false,
        simhash: 0,
        status: PEER_STATUS_INDEXED.into(),
        tier: "E".to_string(),
        tier_since: Some(chrono::Utc::now()),
        quality_score: 0.5,
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: None,
        updated_at: chrono::Utc::now(),
    };
    engine.ingest_peer(mk_peer(-11, "madou_cn", "麻豆传媒国产首发", "每日更新麻豆国产剧情")).await.unwrap();
    engine.ingest_peer(mk_peer(-12, "vpn_help", "机场VPN使用教程", "Clash Verge 小火箭 配置教程")).await.unwrap();
    engine.ingest_peer(mk_peer(-13, "ton_cn", "Keeper 中文频道", "Tonkeeper 钱包 支付 新功能")).await.unwrap();
    engine.ingest_peer(mk_peer(-14, "chigua", "吃瓜娱乐新闻", "每天吃瓜 爆料 搞笑")).await.unwrap();

    let resp = engine
        .search(SearchRequest { raw_query: "麻豆".into(), bot_profile: BotProfileMode::FullAccess, ..Default::default() })
        .await
        .unwrap();
    let peers: Vec<i64> = resp.hits.iter().map(|h| h.document.peer_id).collect();
    assert!(peers.contains(&-11), "the matching channel is found: {peers:?}");
    assert!(peers.iter().all(|p| *p == -11), "nothing unrelated is padded in: {peers:?}");

    let none = engine
        .search(SearchRequest { raw_query: "完全不存在的词汇组合".into(), ..Default::default() })
        .await
        .unwrap();
    assert!(none.hits.is_empty(), "no match means no results, not filler");
}

#[tokio::test]
async fn a_small_group_stuffing_a_popular_name_ranks_below_the_real_channels() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let mk = |id: i64, uname: &str, kind: &str, title: &str, about: &str, members: i32| TgPeer {
        id,
        username: Some(uname.into()),
        invite_hash: None,
        peer_type: kind.into(),
        title: title.into(),
        about: about.into(),
        member_count: members,
        online_count: if kind == "group" { 20 } else { 0 },
        avg_views: 0.0,
        active_posters_ratio: 0.0,
        tgcred_score: 0.2,
        impersonation_risk: false,
        is_nsfw: true,
        simhash: 0,
        status: PEER_STATUS_INDEXED.into(),
        tier: "E".to_string(),
        tier_since: Some(chrono::Utc::now()),
        quality_score: 0.5,
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: None,
        updated_at: chrono::Utc::now(),
    };
    // Production case: SE Asia chat groups whose shared description lists 麻豆 twice.
    let boiler = "#泰国头条 #东南亚 #柬埔寨 #菲律宾 投搞联系: @sbsb 铂莱集团: @bolai 麻豆传媒: @Madou 麻豆交流: @Mianfei 斯里兰卡: @xh123 亚太交流: @xh321 东南亚华人交流群";
    engine.ingest_peer(mk(-21, "xh123", "group", "麻豆斯里兰卡@xh123", boiler, 1462)).await.unwrap();
    engine.ingest_peer(mk(-22, "xh321", "group", "麻豆亚太城交流@xh321", boiler, 1912)).await.unwrap();
    engine.ingest_peer(mk(-23, "mdtv333", "channel", "麻豆传媒国产AV首发", "麻豆传媒 每日更新", 110_552)).await.unwrap();
    engine.ingest_peer(mk(-24, "md91", "channel", "麻豆91/国产AV剧情", "国产剧情 每日更新", 104_849)).await.unwrap();
    // TGCred as production computes it (the groups list each other).
    for (a, b) in [(-21, -22), (-22, -21)] {
        storage
            .record_graph_edge(&GraphEdge { src_peer_id: a, dst_peer_id: b, edge_kind: EdgeKind::Link, weight: 0.5 })
            .await
            .unwrap();
    }
    engine.recompute_tgcred_graph().await.unwrap();

    let resp = engine
        .search(SearchRequest { raw_query: "麻豆".into(), bot_profile: BotProfileMode::FullAccess, ..Default::default() })
        .await
        .unwrap();
    let order: Vec<i64> = resp.hits.iter().map(|h| h.document.peer_id).collect();
    let pos = |id: i64| order.iter().position(|p| *p == id).unwrap_or(usize::MAX);
    assert!(pos(-23) < pos(-21) && pos(-23) < pos(-22), "110k channel first: {order:?}");
    assert!(pos(-24) < pos(-21) && pos(-24) < pos(-22), "105k channel above the 1k groups: {order:?}");
}

#[tokio::test]
async fn a_small_channel_read_beyond_its_subscribers_outranks_a_big_one_with_bought_followers() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let mk = |id: i64, uname: &str, title: &str, members: i32, avg_views: f64| TgPeer {
        id,
        username: Some(uname.into()),
        invite_hash: None,
        peer_type: "channel".into(),
        title: title.into(),
        about: "原创写文 每周更新".into(),
        member_count: members,
        online_count: 0,
        avg_views,
        active_posters_ratio: 0.0,
        tgcred_score: 0.2,
        quality_score: 0.5,
        impersonation_risk: false,
        is_nsfw: true,
        simhash: 0,
        status: PEER_STATUS_INDEXED.into(),
        tier: "E".to_string(),
        tier_since: Some(chrono::Utc::now()),
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: Some(chrono::Utc::now() - chrono::Duration::days(3)),
        updated_at: chrono::Utc::now(),
    };
    // Production case @ruofubaobaoaisese: 1.78k subscribers, ~3.7k views a post.
    // Same relevance (both titles match the query equally); only quality differs.
    engine.ingest_peer(mk(-31, "ruofu", "人妻 写文 小窝", 1780, 3696.0)).await.unwrap();
    // 54k subscribers, ~200 views a post: bought followers.
    engine.ingest_peer(mk(-32, "bigfake", "人妻 写文 合集", 54_000, 200.0)).await.unwrap();
    engine.recompute_tgcred_graph().await.unwrap();

    let q = |id: i64| {
        let s = storage.clone();
        async move { s.get_peer(id).await.unwrap().unwrap().quality_score }
    };
    assert!(q(-31).await > 0.65, "high quality: {}", q(-31).await);
    assert!(q(-32).await < 0.2, "invalid: {}", q(-32).await);
    let resp = engine
        .search(SearchRequest { raw_query: "人妻 写文".into(), bot_profile: BotProfileMode::FullAccess, ..Default::default() })
        .await
        .unwrap();
    let order: Vec<i64> = resp.hits.iter().map(|h| h.document.peer_id).collect();
    assert_eq!(order.first(), Some(&-31), "{order:?}");
}

#[tokio::test]
async fn the_same_query_follows_each_users_taste_for_adult_content() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let mk = |id: i64, uname: &str, title: &str, adult: bool| TgPeer {
        id,
        username: Some(uname.into()),
        invite_hash: None,
        peer_type: "channel".into(),
        title: title.into(),
        about: "每日更新".into(),
        member_count: 50_000,
        online_count: 0,
        avg_views: 0.0,
        active_posters_ratio: 0.0,
        tgcred_score: 0.2,
        quality_score: 0.5,
        impersonation_risk: false,
        is_nsfw: adult,
        simhash: 0,
        status: PEER_STATUS_INDEXED.into(),
        tier: "E".to_string(),
        tier_since: Some(chrono::Utc::now()),
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: None,
        updated_at: chrono::Utc::now(),
    };
    // "国产" is a domestic-porn search for some and a domestic-tech search for others.
    engine.ingest_peer(mk(-41, "gc_av", "国产 精选 合集", true)).await.unwrap();
    engine.ingest_peer(mk(-42, "gc_tech", "国产 芯片 合集", false)).await.unwrap();
    let likes_adult = 1001;
    let avoids_adult = 1002;
    for _ in 0..20 {
        storage.record_adult_signal(likes_adult, true, 2).await.unwrap();
        storage.record_adult_signal(avoids_adult, false, 1).await.unwrap();
    }
    let top = |uid: Option<i64>| {
        let engine = engine.clone();
        async move {
            let resp = engine
                .search(SearchRequest { raw_query: "国产".into(), tg_user_id: uid, bot_profile: BotProfileMode::FullAccess, ..Default::default() })
                .await
                .unwrap();
            resp.hits.first().map(|h| h.document.peer_id)
        }
    };
    assert_eq!(top(Some(likes_adult)).await, Some(-41), "adult first for someone who seeks it");
    assert_eq!(top(Some(avoids_adult)).await, Some(-42), "tech first for someone who never does");
    // Learning from the query itself: an explicit adult search never pushes adult down.
    let resp = engine
        .search(SearchRequest { raw_query: "国产 精选".into(), tg_user_id: Some(avoids_adult), bot_profile: BotProfileMode::FullAccess, ..Default::default() })
        .await
        .unwrap();
    assert!(resp.hits.iter().any(|h| h.document.peer_id == -41), "still found when asked for");
}

#[tokio::test]
async fn collected_tiers_rank_before_uncollected_f_and_g() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();

    fn tier_peer(id: i64, username: &str, tier: &str) -> TgPeer {
        TgPeer {
            id,
            username: Some(username.into()),
            invite_hash: None,
            peer_type: "channel".into(),
            title: format!("tierordercheck {username}"),
            about: "tierordercheck 频道说明".into(),
            member_count: 5_000,
            online_count: 0,
            avg_views: 1_000.0,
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

    engine.ingest_peer(tier_peer(9001, "tier_chan", "D")).await.unwrap();
    engine.ingest_peer(tier_peer(9002, "tier_f", "F")).await.unwrap();
    engine.ingest_peer(tier_peer(9003, "tier_g", "G")).await.unwrap();

    // 重采集不覆盖已有评级；新入库保持空评级。
    engine.ingest_peer(tier_peer(9004, "tier_empty", "")).await.unwrap();
    let mut regathered = tier_peer(9004, "tier_empty", "E");
    regathered.title = "tierordercheck tier_empty recrawled".into();
    engine.ingest_peer(regathered).await.unwrap();
    assert_eq!(h_storage_tier(&storage, 9004).await, "");
    let mut recrawled_d = tier_peer(9001, "tier_chan", "E");
    recrawled_d.title = "tierordercheck tier_chan recrawled".into();
    engine.ingest_peer(recrawled_d).await.unwrap();
    assert_eq!(h_storage_tier(&storage, 9001).await, "D");

    let resp = engine
        .search(SearchRequest {
            raw_query: "tierordercheck".into(),
            page_size: 12,
            bot_profile: BotProfileMode::FullAccess,
            ..Default::default()
        })
        .await
        .unwrap();
    let order: Vec<&str> = resp
        .hits
        .iter()
        .filter_map(|h| h.document.peer_username.as_deref())
        .collect();
    let pos = |name: &str| order.iter().position(|x| *x == name).unwrap_or_else(|| panic!("{name} missing: {order:?}"));
    assert!(pos("tier_chan") < pos("tier_f"), "{order:?}");
    assert!(pos("tier_f") < pos("tier_g"), "{order:?}");
    assert!(pos("tier_g") < pos("tier_empty"), "{order:?}");
}

#[tokio::test]
async fn keyword_rank_active_order_is_delivered_on_exact_search_with_idempotent_events() {
    use chrono::{Duration, Utc};

    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    seed_demo_ecosystem(&engine).await.unwrap();

    let owner = 880_001i64;
    let keyword = "Web3 链上阿尔法";
    let mut slot = storage
        .list_ad_slots(true)
        .await
        .unwrap()
        .into_iter()
        .find(|s| s.kind == AD_KIND_KEYWORD_RANK)
        .unwrap();
    slot.enabled = true;
    slot.duration_days = 30;
    slot.rank_prices_cents = (1..=10).map(|n| n * 1_000).collect();
    let slot = storage.upsert_ad_slot(&slot).await.unwrap();
    storage
        .credit_ad_wallet(owner, 50_000, "dep:kwrank:search", "test deposit")
        .await
        .unwrap();
    let draft = AdOrderDraft {
        slot_id: slot.id,
        request_key: "kwrank:search:active".into(),
        title: "关键词排名测试".into(),
        target_url: "https://t.me/rank_click_target".into(),
        keyword: keyword.into(),
        rank_position: Some(2),
        quoted_price_cents: Some(2_000),
        ..Default::default()
    };
    let order = storage.create_ad_order(owner, &draft).await.unwrap();
    let paid = storage.pay_ad_order(order.id, owner).await.unwrap();
    let active = storage
        .review_ad_order(paid.id, true, "ok")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(active.status, AD_ORDER_ACTIVE);

    let req = SearchRequest {
        raw_query: keyword.into(),
        page_size: 8,
        tg_user_id: Some(owner),
        bot_profile: BotProfileMode::FullAccess,
        record_search_log: true,
        search_task_id: Some(990_001),
        ..Default::default()
    };
    let first = engine.search(req.clone()).await.unwrap();
    assert_eq!(first.ranked_ads.len(), 1, "exact keyword rank ad should be delivered");
    assert_eq!(first.ranked_ads[0].order_id, active.id);
    assert_eq!(first.ranked_ads[0].rank, 2);

    // 聚合搜索重跑同一任务：搜索日志与曝光均只记一次。
    let second = engine.search(req).await.unwrap();
    assert_eq!(second.ranked_ads.len(), 1);
    drain_side_effects(&storage).await;

    let snapshot = storage
        .keyword_traffic_snapshot(keyword, AD_KEYWORD_RANK_COUNT, Utc::now() + Duration::days(1))
        .await
        .unwrap();
    assert_eq!(snapshot.yesterday_searches, 1, "same search_task_id must log once");
    assert_eq!(snapshot.ad_impressions_yesterday, 1, "same task impression must dedupe");
    assert_eq!(snapshot.occupied_ranks, 1);
}


#[tokio::test]
async fn keyword_rank_exact_wins_and_combo_keyword_backfills_as_related_impression() {
    use chrono::{Duration, Utc};

    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    seed_demo_ecosystem(&engine).await.unwrap();

    let owner = 880_002i64;
    let base_keyword = format!("支付{owner}");
    let combo_query = format!("跨境{base_keyword}");
    let mut slot = storage
        .list_ad_slots(true)
        .await
        .unwrap()
        .into_iter()
        .find(|s| s.kind == AD_KIND_KEYWORD_RANK)
        .unwrap();
    slot.enabled = true;
    slot.duration_days = 30;
    slot.rank_prices_cents = (1..=10).map(|n| n * 1_000).collect();
    let slot = storage.upsert_ad_slot(&slot).await.unwrap();
    storage
        .credit_ad_wallet(owner, 50_000, "dep:kwrank:combo", "test deposit")
        .await
        .unwrap();

    let base_order = storage
        .create_ad_order(
            owner,
            &AdOrderDraft {
                slot_id: slot.id,
                request_key: format!("kwrank:combo:{owner}"),
                title: "组合词补位测试".into(),
                target_url: "https://t.me/combo_fill".into(),
                keyword: base_keyword.clone(),
                rank_position: Some(1),
                quoted_price_cents: Some(1_000),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let base_paid = storage.pay_ad_order(base_order.id, owner).await.unwrap();
    let base_active = storage
        .review_ad_order(base_paid.id, true, "ok")
        .await
        .unwrap()
        .unwrap();

    let combo_req = SearchRequest {
        raw_query: combo_query.clone(),
        page_size: 8,
        tg_user_id: Some(owner),
        bot_profile: BotProfileMode::FullAccess,
        record_search_log: true,
        search_task_id: Some(990_101),
        ..Default::default()
    };
    let combo_resp = engine.search(combo_req).await.unwrap();
    assert_eq!(combo_resp.ranked_ads.len(), 1, "base keyword should backfill");
    assert_eq!(combo_resp.ranked_ads[0].order_id, base_active.id);
    drain_side_effects(&storage).await;

    let combo_snapshot = storage
        .keyword_traffic_snapshot(
            &base_keyword,
            AD_KEYWORD_RANK_COUNT,
            Utc::now() + Duration::days(1),
        )
        .await
        .unwrap();
    assert_eq!(
        combo_snapshot.related_impressions_yesterday, 1,
        "combo fallback is an associated impression of the bought keyword"
    );

    // 组合词本身有广告时，优先精确/组合词广告，不再用更短购买词补位。
    let exact_order = storage
        .create_ad_order(
            owner,
            &AdOrderDraft {
                slot_id: slot.id,
                request_key: format!("kwrank:exact:{owner}"),
                title: "组合词自有广告".into(),
                target_url: "https://t.me/exact_wins".into(),
                keyword: combo_query.clone(),
                rank_position: Some(1),
                quoted_price_cents: Some(1_000),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let exact_paid = storage.pay_ad_order(exact_order.id, owner).await.unwrap();
    let exact_active = storage
        .review_ad_order(exact_paid.id, true, "ok")
        .await
        .unwrap()
        .unwrap();

    let exact_req = SearchRequest {
        raw_query: combo_query,
        page_size: 8,
        tg_user_id: Some(owner),
        bot_profile: BotProfileMode::FullAccess,
        record_search_log: true,
        search_task_id: Some(990_102),
        ..Default::default()
    };
    let exact_resp = engine.search(exact_req).await.unwrap();
    assert_eq!(exact_resp.ranked_ads.len(), 1);
    assert_eq!(
        exact_resp.ranked_ads[0].order_id, exact_active.id,
        "the query's own ad takes priority over combo fallback"
    );
    drain_side_effects(&storage).await;

    let combo_snapshot = storage
        .keyword_traffic_snapshot(
            &base_keyword,
            AD_KEYWORD_RANK_COUNT,
            Utc::now() + Duration::days(1),
        )
        .await
        .unwrap();
    assert_eq!(
        combo_snapshot.related_impressions_yesterday, 1,
        "exact ad search must not count as the shorter keyword's related impression"
    );
}
