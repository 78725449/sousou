//! Curation pass over already-indexed peers (rules only; no AI model configured in tests).

use sousou_core::*;
use sousou_crawler::ThreeChannelCrawler;
use sousou_index::SearchEngine;
use sousou_storage::MemoryStorage;
use std::sync::Arc;

fn peer(id: i64, username: &str, title: &str, about: &str) -> TgPeer {
    TgPeer {
        id,
        username: Some(username.into()),
        invite_hash: None,
        peer_type: "channel".into(),
        title: title.into(),
        about: about.into(),
        member_count: 5000,
        online_count: 0,
        avg_views: 0.0,
        active_posters_ratio: 0.0,
        tgcred_score: 0.2,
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
    }
}

#[tokio::test]
async fn rereview_cleans_off_topic_and_harmful_peers_but_respects_admin() {
    let mut config = AppConfig::from_env();
    config.bot_endpoints.clear();
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    for p in [
        peer(-1001, "good_zh", "高清影视资源库", "每日更新中文字幕电影与剧集合集"),
        peer(-1002, "casino_zh", "8T娱乐城 官方-频道", "首存送100% 每日返水 百家乐真人视讯"),
        peer(-1003, "walt_news_cis", "Новости Walt", "Официальные новости кошелька Walt"),
        peer(-1004, "admin_ok_en", "TON Tech", "Technical updates for developers"),
    ] {
        engine.ingest_peer(p).await.unwrap();
    }
    // An admin already approved the English one: automated passes must leave it alone.
    storage
        .record_peer_review(&PeerReview {
            peer_id: -1004,
            verdict: "accept".into(),
            reason_code: String::new(),
            source: "admin".into(),
            note: "keep".into(),
            reviewed_at: chrono::Utc::now(),
        })
        .await
        .unwrap();

    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let summary = crawler.rereview_all(false).await.unwrap();
    assert_eq!(summary.checked, 4);
    assert_eq!(summary.skipped_admin_decided, 1);
    assert_eq!((summary.accepted, summary.rejected), (1, 2));

    let status = |id: i64| {
        let storage = storage.clone();
        async move { storage.get_peer(id).await.unwrap().unwrap().status }
    };
    assert_eq!(status(-1001).await, "indexed");
    assert_eq!(status(-1002).await, "hidden", "casino is hidden for good");
    assert!(storage.is_peer_blacklisted(-1002, Some("casino_zh")).await.unwrap());
    assert_eq!(status(-1003).await, "hidden", "off-language is hidden");
    assert!(!storage.is_peer_blacklisted(-1003, Some("walt_news_cis")).await.unwrap());
    assert_eq!(status(-1004).await, "indexed", "admin decision stands");
    assert_eq!(storage.get_peer_review(-1002).await.unwrap().unwrap().reason_code, "gambling");

    // Retired / taken-down peers no longer surface in search.
    let hits = engine
        .search(SearchRequest { raw_query: "娱乐城".into(), ..Default::default() })
        .await
        .unwrap();
    assert!(hits.hits.iter().all(|h| h.document.peer_id != -1002));
}

fn post(peer_id: i64, msg_id: i64, body: &str) -> IndexedDocument {
    IndexedDocument {
        doc_id: format!("msg:{peer_id}:{msg_id}"),
        doc_kind: DocKind::Post,
        peer_id,
        peer_username: Some("adult_chan".into()),
        peer_title: "成人影视".into(),
        message_id: Some(msg_id),
        url: format!("https://t.me/adult_chan/{msg_id}"),
        title: body.chars().take(20).collect(),
        body: body.into(),
        media_codes: vec![],
        media_meta: MediaMeta::default(),
        media_fingerprint: 0,
        is_nsfw: true,
        has_vector: false,
        tier: String::new(),
        status: PEER_STATUS_INDEXED.to_string(),
        gate_reason: String::new(),
        views: 0,
        forwards: 0,
        replies: 0,
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: chrono::Utc::now(),
        indexed_at: chrono::Utc::now(),
    }
}

#[tokio::test]
async fn flagged_messages_are_kept_hidden_and_a_repeat_holds_the_channel_instead_of_blacklisting_it() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let id = -2001;
    engine.ingest_peer(peer(id, "adult_chan", "日本AV 中文字幕", "每日更新成人影片合集")).await.unwrap();
    engine.ingest_document(post(id, 1, "今日新片 高清中字 完整版在线观看")).await.unwrap();

    // Minor-coded term + sexual term in one message: the row is kept hidden for the data
    // plane; one stray post does not hide the whole channel.
    engine.ingest_document(post(id, 2, "萝莉 色色 合集")).await.unwrap();
    let doc2 = storage.get_document(&format!("msg:{id}:2")).await.unwrap().expect("unsafe row kept for data");
    assert_eq!((doc2.status.as_str(), doc2.gate_reason.as_str()), ("hidden", "csam"));
    assert_eq!(storage.get_peer(id).await.unwrap().unwrap().status, "indexed", "first hit: post only");
    // Up to the threshold (10 by default) only the posts are hidden...
    for n in 0..8 {
        engine.ingest_document(post(id, 100 + n, &format!("萝莉 色色 合集 第{n}弹"))).await.unwrap();
    }
    assert_eq!(storage.get_peer(id).await.unwrap().unwrap().status, "indexed", "9 hits: posts only");
    // ...the 10th holds the channel for a human, not blacklisted behind the admin's back.
    engine.ingest_document(post(id, 4, "萝莉 色色 新合集")).await.unwrap();
    assert_eq!(storage.get_peer(id).await.unwrap().unwrap().status, "hidden");
    assert!(!storage.is_peer_blacklisted(id, Some("adult_chan")).await.unwrap());
    let review = storage.get_peer_review(id).await.unwrap().unwrap();
    assert_eq!((review.verdict.as_str(), review.reason_code.as_str()), ("review", "csam_suspect"));
    assert!(storage.get_document(&format!("msg:{id}:2")).await.unwrap().is_some(), "unsafe row retained");
    assert!(storage.get_document(&format!("msg:{id}:1")).await.unwrap().is_some(), "kept for the reviewer");

    // After an admin approved the channel, a repeat hit only hides that message.
    storage.set_peer_status(id, "indexed").await.unwrap();
    storage
        .record_peer_review(&PeerReview {
            peer_id: id,
            verdict: "accept".into(),
            reason_code: String::new(),
            source: "admin".into(),
            note: "checked".into(),
            reviewed_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
    engine.ingest_document(post(id, 3, "萝莉 色色 合集")).await.unwrap();
    assert_eq!(storage.get_peer(id).await.unwrap().unwrap().status, "indexed");
    let doc3 = storage.get_document(&format!("msg:{id}:3")).await.unwrap().unwrap();
    assert_eq!((doc3.status.as_str(), doc3.gate_reason.as_str()), ("hidden", "csam"));

    // A hard-block phrase in a post hides the channel at once, even an approved one, for a
    // human to confirm; the row itself stays hidden (not deleted, not blacklisted).
    engine.ingest_document(post(id, 5, "出售儿童色情资源")).await.unwrap();
    assert_eq!(storage.get_peer(id).await.unwrap().unwrap().status, "hidden");
    assert!(!storage.is_peer_blacklisted(id, Some("adult_chan")).await.unwrap());
    let doc5 = storage.get_document(&format!("msg:{id}:5")).await.unwrap().expect("hard-block row kept");
    assert_eq!((doc5.status.as_str(), doc5.gate_reason.as_str()), ("hidden", "safety_redline"));
    // News on such a case, and a rule forbidding it, are indexed normally.
    let news = -2002;
    engine.ingest_peer(peer(news, "sea_news", "东南亚大事件", "东南亚新闻 爆料")).await.unwrap();
    engine.ingest_document(post(news, 1, "警方通报：一男子涉嫌猥亵幼女已被刑拘")).await.unwrap();
    engine.ingest_document(post(news, 2, "本频道只发新闻，严禁儿童色情内容，违者封禁")).await.unwrap();
    assert_eq!(storage.get_peer(news).await.unwrap().unwrap().status, "indexed");
    // In a channel's own name the phrase still takes it down for good.
    assert!(engine.ingest_peer(peer(-2003, "bad_name", "儿童色情资源分享", "")).await.is_err());
    assert!(storage.is_peer_blacklisted(-2003, Some("bad_name")).await.unwrap());
}

#[tokio::test]
async fn rereview_retires_tiny_discovered_peers_but_keeps_groups_the_bot_serves() {
    let mut config = AppConfig::from_env();
    config.bot_endpoints.clear();
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let mut farm = peer(-3001, "sdfghdtb", "中文搜索导航群组【搜你所想】", "");
    farm.member_count = 25;
    let mut directory = peer(-3002, "nav_mid", "资源导航中心", "每日更新");
    directory.member_count = 800;
    let mut served = peer(-3003, "my_small_group", "小区业主交流群", "邻里互助");
    served.member_count = 40;
    for p in [farm, directory, served] {
        engine.ingest_peer(p).await.unwrap();
    }
    storage
        .upsert_group_settings(&GroupSettings {
            chat_id: -3003,
            chat_title: "小区业主交流群".into(),
            chat_username: Some("my_small_group".into()),
            owner_tg_uid: 1,
            trigger_mode: "prefix".into(),
            auto_delete_secs: 60,
            allow_public_index: true,
            safe_mode: false,
            ..Default::default()
        })
        .await
        .unwrap();

    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    crawler.rereview_all(false).await.unwrap();
    let st = |id: i64| {
        let s = storage.clone();
        async move { s.get_peer(id).await.unwrap().unwrap().status }
    };
    assert_eq!(st(-3001).await, "hidden", "tiny link-farm group retired");
    assert_eq!(storage.get_peer_review(-3001).await.unwrap().unwrap().reason_code, "too_small");
    assert_eq!(st(-3002).await, "hidden", "mid-size directory-style group is a link farm");
    assert_eq!(storage.get_peer_review(-3002).await.unwrap().unwrap().reason_code, "spam_directory");
    assert_eq!(st(-3003).await, "indexed", "a group the bot was added to is kept");
    assert!(!storage.is_peer_blacklisted(-3001, Some("sdfghdtb")).await.unwrap(), "retired, not blacklisted");
}

#[tokio::test]
async fn rereview_folds_one_group_under_several_usernames_into_one_entry() {
    let mut config = AppConfig::from_env();
    config.bot_endpoints.clear();
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let group = |id: i64, uname: &str, members: i32| {
        let mut p = peer(id, uname, "SM女王伪娘-TS交友", "同城交友 每日分享");
        p.peer_type = "group".into();
        p.member_count = members;
        p
    };
    // One chat reachable as @smvts, @ts202112ts and @ts20224, crawled minutes apart.
    for p in [group(-4001, "ts202112ts", 74256), group(-4002, "smvts", 74259), group(-4003, "ts20224", 74256)] {
        engine.ingest_peer(p).await.unwrap();
    }
    // A held peer is part of the pass too (it used to be skipped on PostgreSQL).
    let mut tiny_held = peer(-4004, "mkvhy", "小群", "");
    tiny_held.peer_type = "group".into();
    tiny_held.member_count = 11;
    tiny_held.status = "hidden".into();
    engine.ingest_peer(tiny_held).await.unwrap();

    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let summary = crawler.rereview_all(false).await.unwrap();
    assert_eq!(summary.duplicates_merged, 2, "{summary:?}");
    let st = |id: i64| {
        let s = storage.clone();
        async move { s.get_peer(id).await.unwrap().unwrap().status }
    };
    assert_eq!(st(-4002).await, "indexed", "the plain handle is kept");
    assert_eq!(st(-4001).await, "hidden");
    assert_eq!(st(-4003).await, "hidden");
    let review = storage.get_peer_review(-4001).await.unwrap().unwrap();
    assert_eq!(review.reason_code, "duplicate");
    assert!(review.note.contains("@smvts"), "{}", review.note);
    assert!(!storage.is_peer_blacklisted(-4001, Some("ts202112ts")).await.unwrap(), "an alias is retired, not banned");
    assert_eq!(st(-4004).await, "hidden", "held tiny peers are size-gated too");
}

#[tokio::test]
async fn adult_channels_are_labelled_even_when_an_admin_approved_them() {
    let mut config = AppConfig::from_env();
    config.bot_endpoints.clear();
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    // Production case @cosywdj: none of the old fixed adult words, only 涩涩.
    let mut cos = peer(-5001, "cosywdj", "向晚严选【Cosplay涩涩】", "好久不涩了— 欢迎一起涩涩 争取日更");
    cos.member_count = 238_000;
    engine.ingest_peer(cos).await.unwrap();
    assert!(storage.get_peer(-5001).await.unwrap().unwrap().is_nsfw, "labelled on ingest");
    // A peer stored before the wider list existed, then approved by an admin.
    storage.set_peer_nsfw(-5001, false).await.unwrap();
    storage
        .record_peer_review(&PeerReview {
            peer_id: -5001,
            verdict: "accept".into(),
            reason_code: String::new(),
            source: "admin".into(),
            note: String::new(),
            reviewed_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
    engine.ingest_peer(peer(-5002, "news_cn", "每日新闻速递", "国内外时事新闻")).await.unwrap();

    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let summary = crawler.rereview_all(false).await.unwrap();
    assert_eq!(summary.marked_adult, 1, "{summary:?}");
    assert!(storage.get_peer(-5001).await.unwrap().unwrap().is_nsfw);
    assert!(!storage.get_peer(-5002).await.unwrap().unwrap().is_nsfw);

    // The iOS-safe bot hides the whole channel, not only posts that mention adult words.
    engine
        .ingest_document({
            // A post with no adult words of its own.
            let mut d = post(-5001, 12, "向晚 新作 第 12 期 cosplay 合集");
            d.is_nsfw = false;
            d.peer_username = Some("cosywdj".into());
            d.peer_title = "向晚严选【Cosplay涩涩】".into();
            d
        })
        .await
        .unwrap();
    let safe = engine
        .search(SearchRequest { raw_query: "向晚".into(), bot_profile: BotProfileMode::SafeIos, ..Default::default() })
        .await
        .unwrap();
    assert!(safe.hits.iter().all(|h| h.document.peer_id != -5001), "{:?}", safe.hits.iter().map(|h| &h.document.title).collect::<Vec<_>>());
    let full = engine
        .search(SearchRequest { raw_query: "向晚".into(), bot_profile: BotProfileMode::FullAccess, ..Default::default() })
        .await
        .unwrap();
    assert!(full.hits.iter().any(|h| h.document.peer_id == -5001), "still found by the full bot");
}

#[tokio::test]
async fn rereview_sweeps_stored_posts_with_the_current_safety_rules() {
    let mut config = AppConfig::from_env();
    config.bot_endpoints.clear();
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let mut chan = peer(-6001, "escort_ph", "马尼拉修车 上门", "菲律宾 马尼拉 上门服务");
    chan.member_count = 989;
    engine.ingest_peer(chan).await.unwrap();
    engine.ingest_document(post(-6001, 1, "中国 20岁 163cm 45kg 上门 过夜 价格私聊")).await.unwrap();
    // Stored before the age check existed (the production post, written straight to storage),
    // plus nine more: ten hits hold the channel.
    let mut bad = post(-6001, 2, "第一次下海 处女刚没有 喜欢年纪小的 可以下手了 才15岁 多多照顾");
    bad.is_nsfw = true;
    storage.upsert_document(&bad).await.unwrap();
    for n in 0..9 {
        let mut more = post(-6001, 100 + n, &format!("新到 处女 才16岁 上门 包夜 {n}号"));
        more.is_nsfw = true;
        storage.upsert_document(&more).await.unwrap();
    }

    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let summary = crawler.rereview_all(false).await.unwrap();
    assert_eq!(summary.unsafe_posts_hidden, 10, "{summary:?}");
    assert_eq!(storage.get_peer(-6001).await.unwrap().unwrap().status, "hidden", "hidden until a human decides");
    assert_eq!(storage.get_peer_review(-6001).await.unwrap().unwrap().reason_code, "csam_suspect");
    let ids = storage.list_peer_document_ids(-6001).await.unwrap();
    assert!(ids.contains(&bad.doc_id), "the post row stays in the data plane: {ids:?}");
    let swept = storage.get_document(&bad.doc_id).await.unwrap().expect("swept row kept");
    assert_eq!((swept.status.as_str(), swept.gate_reason.as_str()), ("hidden", "csam"));
}

#[tokio::test]
async fn lure_ads_are_stored_hidden_and_old_ones_are_swept_without_holding_the_channel() {
    let mut config = AppConfig::from_env();
    config.bot_endpoints.clear();
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    engine.ingest_peer(peer(-7001, "gaoxiaol", "宫本武藏（语音包）【老哥社群】", "老哥社群 每日更新")).await.unwrap();
    engine.ingest_document(post(-7001, 1, "今日更新：第 3 期语音包合集，共 42 条，音质 320k，已整理分类")).await.unwrap();
    let ad = post(-7001, 1705, "🔥🔥🔥 同学聚会变成多人淫趴，资源太敏感，频道不能发，自行加群搜索观看吧 👇👇👇 https://t.me/+p1Jq4GnK42hiYjg1");
    // 软门禁：广告入库但隐藏（带原因标记），不进全文索引。
    engine.ingest_document(ad.clone()).await.unwrap();
    let stored = storage.get_document(&ad.doc_id).await.unwrap().expect("ad stored hidden");
    assert_eq!(stored.status, "hidden", "ad is hidden, not dropped");
    assert_eq!(stored.gate_reason, "lure_ad");
    // ...and ones stored before the rule existed are swept (hidden + marked).
    storage.upsert_document(&ad).await.unwrap();
    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let summary = crawler.rereview_all(false).await.unwrap();
    assert_eq!(summary.gated_posts, 1, "{summary:?}");
    let swept = storage.get_document(&ad.doc_id).await.unwrap().expect("swept ad row kept");
    assert_eq!(swept.status, "hidden");
    assert_eq!(swept.gate_reason, "lure_ad");
    assert_eq!(storage.get_peer(-7001).await.unwrap().unwrap().status, "indexed", "an ad does not hold the channel");
}

#[tokio::test]
async fn a_promotion_pasted_into_many_channels_is_hidden_but_the_advertisers_copy_and_news_reposts_stay() {
    let mut config = AppConfig::from_env();
    config.bot_endpoints.clear();
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let names = ["chigua_a", "zhongwen_b", "tangguo_c", "kaiche"];
    for (i, n) in names.iter().enumerate() {
        engine.ingest_peer(peer(-8001 - i as i64, n, &format!("频道 {n}"), "每日更新")).await.unwrap();
    }
    let promo = "《全网开车俱乐部》 付费群主要收录各大付费平台的资源内容 自助投币入群机器人 永久导航站 @kaiche 群主自整理上传";
    let news = "北京飞多伦多的航班今天因天气原因延误三小时，乘客在机场滞留，航空公司表示将安排餐食";
    let doc = |i: usize, msg: i64, body: &str| {
        let mut d = post(-8001 - i as i64, msg, body);
        d.peer_username = Some(names[i].to_string());
        d.is_nsfw = false;
        d
    };
    // Paid placements in three channels, plus the advertiser's own post.
    engine.ingest_document(doc(0, 1, promo)).await.unwrap();
    engine.ingest_document(doc(1, 1, promo)).await.unwrap();
    engine.ingest_document(doc(2, 1, promo)).await.unwrap(); // third copy: hidden on arrival
    engine.ingest_document(doc(3, 1, promo)).await.unwrap(); // names itself: kept
    // A news item reposted by three channels, no link to anyone: kept everywhere.
    for i in 0..3 {
        engine.ingest_document(doc(i, 2, news)).await.unwrap();
    }
    let has = |i: usize, msg: i64| {
        let s = storage.clone();
        async move { s.list_peer_document_ids(-8001 - i as i64).await.unwrap().iter().any(|id| id.ends_with(&format!(":{msg}"))) }
    };
    // 第三份跨频道复制广告：入库但隐藏（带 gate_reason）。
    let third = storage.get_document(&format!("msg:{}:1", -8003)).await.unwrap().expect("third copy row kept");
    assert_eq!(third.status, "hidden", "third placement hidden");
    assert_eq!(third.gate_reason, "cross_posted_ad");
    assert!(has(3, 1).await, "advertiser keeps its own post");

    // 重扫：更早的两份也转为隐藏 + 标记（行保留）。
    let crawler = ThreeChannelCrawler::new(&config, { let __idx: Arc<dyn sousou_core::IndexPort> = engine.clone(); __idx }).await;
    let summary = crawler.rereview_all(false).await.unwrap();
    assert!(summary.gated_posts >= 2, "{summary:?}");
    for i in 0..2 {
        let d = storage.get_document(&format!("msg:{}:1", -8001 - i as i64)).await.unwrap().expect("row kept");
        assert_eq!(d.status, "hidden", "earlier placement hidden");
    }
    assert!(has(3, 1).await, "advertiser's copy survives the sweep");
    for i in 0..3 {
        assert!(has(i, 2).await, "news repost in channel {i} kept");
    }
}

#[tokio::test]
async fn batched_ingest_stores_like_single_ingest_and_still_enforces_safety() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let mut chan = peer(-9001, "batch_chan", "影视资源频道", "每日更新");
    chan.member_count = 20_000;
    engine.ingest_peer(chan).await.unwrap();
    let mk = |msg: i64, body: &str| {
        let mut d = post(-9001, msg, body);
        d.peer_username = Some("batch_chan".into());
        d.is_nsfw = false;
        d
    };
    let docs = vec![
        mk(1, "今日更新 第 3 集 1080P 中字 全集合集已整理"),
        mk(2, "第 4 集 4K 蓝光原盘 中文字幕 完整正片"),
        mk(3, "第一次下海 处女刚没有 喜欢年纪小的 才15岁 多多照顾"),
        mk(4, "111"),
    ];
    let stored = engine.ingest_documents(docs).await;
    assert_eq!(stored, 4, "all four rows are stored in the data plane; gate only sets default visibility");
    let ids = storage.list_peer_document_ids(-9001).await.unwrap();
    assert!(ids.iter().any(|i| i.ends_with(":1")) && ids.iter().any(|i| i.ends_with(":2")), "{ids:?}");
    assert!(ids.iter().any(|i| i.ends_with(":3")), "unsafe post kept hidden: {ids:?}");
    let unsafe_doc = storage.get_document("msg:-9001:3").await.unwrap().expect("unsafe row kept");
    assert_eq!((unsafe_doc.status.as_str(), unsafe_doc.gate_reason.as_str()), ("hidden", "csam"));
    let noise = storage.get_document("msg:-9001:4").await.unwrap().expect("noise row kept");
    assert_eq!((noise.status.as_str(), noise.gate_reason.as_str()), ("hidden", "low_value_noise"));
    assert_eq!(storage.get_peer(-9001).await.unwrap().unwrap().status, "indexed", "one hit hides the post only");
    // A news report on such a case is kept.
    engine.ingest_documents(vec![mk(5, "警方抓获一名嫌疑人，涉嫌诱骗未成年少女裸聊，受害者年仅15岁")]).await;
    assert!(storage.list_peer_document_ids(-9001).await.unwrap().iter().any(|i| i.ends_with(":5")), "news kept");
    // Reaching the threshold (10 unsafe posts) holds the channel, as with single ingest.
    engine.ingest_documents((0..9).map(|n| mk(10 + n, &format!("第一次下海 处女 才16岁 喜欢年纪小的来 {n}号"))).collect()).await;
    assert_eq!(storage.get_peer(-9001).await.unwrap().unwrap().status, "hidden");
}

#[tokio::test]
async fn harmful_content_is_stored_hidden_with_marks_and_never_dropped() {
    let storage = Arc::new(MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    let id = -9101;
    engine.ingest_peer(peer(id, "risk_chan", "测试内容频道", "每日更新")).await.unwrap();
    let mk = |msg: i64, body: &str| {
        let mut d = post(id, msg, body);
        d.peer_username = Some("risk_chan".into());
        d.peer_title = "测试内容频道".into();
        d.is_nsfw = false;
        d
    };
    let docs = vec![
        mk(1, "澳门娱乐城 百家乐 真人视讯 首存送彩金 返水"),
        mk(2, "跑分 洗钱 代收代付 卡商 黑u"),
        mk(3, "苹果 香蕉 橘子 葡萄 西瓜 草莓 芒果 菠萝 桃子 梨子 樱桃 柠檬 石榴 柚子 橙子 椰子 木瓜 蓝莓 树莓 橄榄 李子 杏子 枣子 柿子 山楂 荔枝 龙眼 枇杷 杨梅 桑葚"),
    ];
    for doc in docs {
        engine.ingest_document(doc).await.unwrap();
    }
    let expect = |id: &str, reason: &str| {
        let s = storage.clone();
        let id = id.to_string();
        let reason = reason.to_string();
        async move {
            let d = s.get_document(&id).await.unwrap().expect("row kept");
            assert_eq!(d.status, "hidden");
            assert_eq!(d.gate_reason, reason);
            let anns = s.list_annotations("content", &d.doc_id).await.unwrap_or_default();
            let marks: Vec<String> = sousou_algo::badges_from_annotations(&anns)
                .iter()
                .filter_map(|m| m.get("key").and_then(|v| v.as_str()).map(str::to_string))
                .collect();
            (d, marks)
        }
    };
    let (_, gamb_marks) = expect("msg:-9101:1", "gambling").await;
    assert!(gamb_marks.contains(&"gambling".to_string()), "{gamb_marks:?}");
    let (_, fraud_marks) = expect("msg:-9101:2", "fraud").await;
    assert!(fraud_marks.contains(&"fraud".to_string()), "{fraud_marks:?}");
    let (_, stuff_marks) = expect("msg:-9101:3", "keyword_stuffing").await;
    assert!(stuff_marks.contains(&"keyword_stuffing".to_string()), "{stuff_marks:?}");
    assert_eq!(storage.get_peer(id).await.unwrap().unwrap().status, "indexed", "harmful content does not hold the peer by itself");
    // Hidden gate rows do not enter the search index until an admin flips the switch.
    let hits = engine
        .search(SearchRequest { raw_query: "百家乐".into(), bot_profile: BotProfileMode::FullAccess, ..Default::default() })
        .await
        .unwrap();
    assert!(hits.hits.iter().all(|h| h.document.doc_id != "msg:-9101:1"), "hidden gambling row must not be searchable");

    // Safety rows are also retained in the data plane and carry their own marks.
    let sid = -9102;
    engine.ingest_peer(peer(sid, "risk_chan2", "测试内容频道二", "每日更新")).await.unwrap();
    let mut csam = post(sid, 1, "萝莉 色色 合集");
    csam.is_nsfw = false;
    engine.ingest_document(csam).await.unwrap();
    let mut hard = post(sid, 2, "出售儿童色情资源");
    hard.is_nsfw = false;
    engine.ingest_document(hard).await.unwrap();
    let (csam_doc, csam_marks) = expect("msg:-9102:1", "csam").await;
    assert!(csam_marks.contains(&"csam".to_string()), "{csam_marks:?}");
    assert!(csam_doc.status == "hidden");
    let (hard_doc, hard_marks) = expect("msg:-9102:2", "safety_redline").await;
    assert!(hard_marks.contains(&"safety_redline".to_string()), "{hard_marks:?}");
    assert!(hard_doc.status == "hidden");
}
