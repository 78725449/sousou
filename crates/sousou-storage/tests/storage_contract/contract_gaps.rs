//! 双后端契约补齐（审计工单 M-14 点名的三处「PG 侧只做过编译验证、没在真 PG 上跑过」的 SQL）：
//!
//! 1. `list_ad_revenue_candidates` —— **M-2**：广告分成候选必须按「已投放订单 + 目标群主 + 分成比例」
//!    三个条件筛出来，且已经被 `adrev:order:{id}` 记账过的订单不再出现。PG 侧是 LATERAL + LIMIT 1
//!    的 chat_id→username 双路匹配，最容易和 memory 侧漂移（多条 group_settings 命中同一 target）。
//! 2. `search_peers_admin` —— **M-3**：后台频道检索必须**大小写不敏感**匹配 title / username。
//!    PG 侧靠 `LOWER(...) LIKE LOWER($1)`，memory 侧靠 `to_lowercase().contains()`；
//!    任一侧忘了 LOWER，运维就搜不到自己刚加的频道。
//! 3. `bot_daily_growth` —— **M-6**：每日增长必须按**自然日**（北京时间 UTC+8）对齐，
//!    PG 侧靠 `created_at AT TIME ZONE 'Asia/Shanghai'::date`，memory 侧靠 `beijing_day()`。
//!    时区一错，用户看到的「今天」会整体偏移一天。
//!
//! MemoryStorage 始终运行；设置 TEST_DATABASE_URL / TEST_REDIS_URL 时同一套断言验证 PostgreSQL。

use chrono::{Duration, Utc};
use sousou_core::*;
use std::time::{SystemTime, UNIX_EPOCH};

// 后端工厂统一放在 `storage_contract/backends.rs`（memory 恒跑，PG 由 env gate）。
// `#[path]` 而不是 `super::`：确保本模块既能在 `storage_contract` 目标里跑，
// 也能在 `pg_contract_env` 这类「只要 PG」的目标里被复用。
#[path = "backends.rs"]
mod backends;
use backends::{backends, Store};

fn uid() -> i64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos() as i64;
    static SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    930_000_000_000
        + (nanos % 1_000_000_000) * 100
        + SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 100
}

// ---------------------------------------------------------------------------
// M-2：list_ad_revenue_candidates
// ---------------------------------------------------------------------------

async fn add_slot(
    store: &Store,
    kind: &str,
    price_cents: i64,
    target_chat: &str,
    revenue_share_bps: i32,
) -> AdSlot {
    let id = uid();
    store
        .upsert_ad_slot(&AdSlot {
            id: 0,
            slot_key: format!("test_{kind}_{id}"),
            name: format!("测试{kind}"),
            kind: kind.to_string(),
            description: "M-14 contract".into(),
            price_cents,
            duration_days: 7,
            capacity: 5,
            target_chat: target_chat.to_string(),
            revenue_share_bps,
            rank_prices_cents: Vec::new(),
            enabled: true,
        })
        .await
        .unwrap()
}

fn order_draft(slot_id: i64, key: &str) -> AdOrderDraft {
    AdOrderDraft {
        slot_id,
        request_key: key.to_string(),
        title: "M-14 分成广告".into(),
        target_url: "https://t.me/example".into(),
        keyword: String::new(),
        content: "M-14 频道分成契约".into(),
        match_mode: "broad".into(),
        is_nsfw: false,
        target_chat: String::new(),
        rank_position: None,
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ad_revenue_candidates_pick_activated_order_and_owner() {
    for (name, store) in backends().await {
        let owner = uid();
        let beneficiary = uid();
        let chat_id = -1_000_000_000_000i64 - (uid() % 900_000_000_000);

        // 目标群配置：owner_tg_uid 就是「这个频道广告分成打给谁」。
        store
            .upsert_group_settings(&GroupSettings {
                chat_id,
                chat_title: "M-14 分成测试频道".into(),
                chat_username: Some(format!("m14eq{}", uid() % 100_000)),
                owner_tg_uid: beneficiary,
                ..Default::default()
            })
            .await
            .unwrap();
        store
            .credit_ad_wallet(owner, 3_000, &format!("m14ep:{owner}"), "M-14 deposit")
            .await
            .unwrap();

        // 3000 bps（30%）的分成比例，price 1000 分 → 候选恒等于 revenue_cents() == 300。
        let slot = add_slot(&store, AD_KIND_CHANNEL_AD, 1_000, &chat_id.to_string(), 3_000).await;
        let order = store
            .create_ad_order(owner, &order_draft(slot.id, &format!("m14cand:{owner}")))
            .await
            .unwrap();
        store.pay_ad_order(order.id, owner).await.unwrap();

        // 未投放（dispatching）的订单不该出现在候选里。
        let dispatching = store
            .review_ad_order(order.id, true, "ok")
            .await
            .unwrap()
            .unwrap();
        assert!(
            store
                .list_ad_revenue_candidates()
                .await
                .unwrap()
                .iter()
                .all(|c| c.order_id != order.id),
            "[{name}] dispatching order must not be a revenue candidate (status={})",
            dispatching.status
        );

        // 投放成功 → active → 成为候选，beneficiary 是群主而不是下单人（M-2 的核心口径）。
        let active = store
            .mark_ad_order_delivered(order.id, Some(901))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(active.status, AD_ORDER_ACTIVE, "[{name}]");
        let candidate = store
            .list_ad_revenue_candidates()
            .await
            .unwrap()
            .into_iter()
            .find(|c| c.order_id == order.id)
            .unwrap_or_else(|| panic!("[{name}] activated order missing from revenue candidates"));
        assert_eq!(
            candidate.beneficiary_uid, beneficiary,
            "[{name}] beneficiary must be the target chat owner, not the buyer"
        );
        assert_eq!(candidate.revenue_share_bps, 3_000, "[{name}]");
        assert_eq!(candidate.price_cents, 1_000, "[{name}]");
        assert_eq!(candidate.revenue_cents(), 300, "[{name}] 30% of 1000 cents");
        assert!(
            candidate.target_chat.contains(&chat_id.to_string())
                || candidate.target_chat.contains("@"),
            "[{name}] unexpected target_chat {:?}",
            candidate.target_chat
        );

        // 记账后（adrev:order:{id}）不再出候选 —— PG 侧 NOT EXISTS 分支。
        let (credited, credited_cents) = settle_ad_revenues(&*store, Utc::now()).await.unwrap();
        assert!(credited >= 1 && credited_cents >= 300, "[{name}]");
        assert!(
            store
                .list_ad_revenue_candidates()
                .await
                .unwrap()
                .iter()
                .all(|c| c.order_id != order.id),
            "[{name}] settled order must drop out of the candidate set"
        );
    }
}

// ---------------------------------------------------------------------------
// M-3：search_peers_admin 大小写不敏感
// ---------------------------------------------------------------------------

fn peer(id: i64, username: &str, title: &str) -> TgPeer {
    TgPeer {
        id,
        username: Some(username.to_string()),
        invite_hash: None,
        peer_type: "channel".into(),
        title: title.to_string(),
        about: String::new(),
        member_count: 10,
        online_count: 0,
        avg_views: 0.0,
        active_posters_ratio: 0.0,
        tgcred_score: 0.2,
        impersonation_risk: false,
        is_nsfw: false,
        simhash: 0,
        status: PEER_STATUS_INDEXED.into(),
        tier: "E".to_string(),
        tier_since: Some(Utc::now()),
        quality_score: 0.5,
        resident_account_id: None,
        last_crawled_msg_id: 0,
        last_message_at: None,
        updated_at: Utc::now(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn admin_peer_search_is_case_insensitive() {
    for (name, store) in backends().await {
        let suffix = uid();
        let peer_id = -(9_000_000_000i64 + (suffix % 900_000_000));
        store
            .upsert_peer(&peer(
                peer_id,
                &format!("M14CaseUser{suffix}"),
                &format!("M14标题大小写{suffix}"),
            ))
            .await
            .unwrap();

        // 1) 用户名：全大写 / 全小写 / 带 @ 前缀，三种写法都要能搜到（PG 侧是 $1 LIKE 的 LOWER 比较）。
        for q in [
            format!("M14CASEUSER{suffix}"),
            format!("m14caseuser{suffix}"),
            format!("@M14CaseUser{suffix}"),
        ] {
            let hits = store
                .search_peers_admin(Some(&q), None, 50, 0)
                .await
                .unwrap();
            assert!(
                hits.iter().any(|v| v.peer.id == peer_id),
                "[{name}] username query {q:?} must be case-insensitive"
            );
        }

        // 2) 标题：中文标题里混进的 ASCII 部分同样要大小写不敏感。
        let hits = store
            .search_peers_admin(Some(&format!("m14标题大小写{suffix}")), None, 50, 0)
            .await
            .unwrap();
        assert!(
            hits.iter().any(|v| v.peer.id == peer_id),
            "[{name}] title query must be case-insensitive"
        );

        // 3) 后台视图要带上文档数/审核等派生字段（PG 是子查询 + LEFT JOIN，不能因为过滤改了就丢列）。
        let hit = hits.iter().find(|v| v.peer.id == peer_id).unwrap();
        assert_eq!(hit.peer.title, format!("M14标题大小写{suffix}"), "[{name}]");
        assert_eq!(
            hit.peer.username.as_deref(),
            Some(format!("M14CaseUser{suffix}").as_str()),
            "[{name}]"
        );

        // 4) status 过滤与 limit 仍然生效（LIKE 参数化后 offset/limit 绑定没错位）。
        let hidden = store
            .search_peers_admin(
                Some(&format!("m14caseuser{suffix}")),
                Some(PEER_STATUS_HIDDEN),
                50,
                0,
            )
            .await
            .unwrap();
        assert!(
            hidden.iter().all(|v| v.peer.id != peer_id),
            "[{name}] status filter must still exclude an indexed peer"
        );
        let capped = store
            .search_peers_admin(Some(&format!("m14caseuser{suffix}")), None, 1, 0)
            .await
            .unwrap();
        assert!(capped.len() <= 1, "[{name}] limit=1 must be honoured");
    }
}

// ---------------------------------------------------------------------------
// M-6：bot_daily_growth 自然日对齐（北京时间 UTC+8）
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bot_daily_growth_aligns_to_beijing_calendar_days() {
    for (name, store) in backends().await {
        let bot = format!("m14bot{}", uid());
        let user = uid();
        let yesterday_date = beijing_day(Utc::now()) - Duration::days(1);
        let yesterday = yesterday_date.format("%Y-%m-%d").to_string();
        // 用「北京时间昨天的正午」当落点：离自然日边界 12 小时，
        // 测试跑在 UTC 16:00 附近（= 北京零点）也不会跨桶。
        let (day_start, _) = beijing_day_bounds(yesterday_date);
        let stamp = day_start + Duration::hours(12);

        store
            .create_search_task(&SearchTask {
                query_token: format!("m14q_{}", uid()),
                entry_kind: "bot_private".into(),
                bot_id: 1,
                bot_username: bot.clone(),
                chat_id: 0,
                chat_title: String::new(),
                tg_user_id: Some(user),
                user_name: "m14".into(),
                keyword: format!("m14 kw {user}"),
                status: "done".into(),
                // 显式指定 created_at → PG 侧走 COALESCE($21, NOW())，memory 直接用该字段，
                // 两边都落在「北京时间昨天」这一自然日桶里。
                created_at: Some(stamp),
                ..Default::default()
            })
            .await
            .unwrap();

        // 一条曝光事件，同样落在昨天（occurred_at 由 TrafficEvent::new 置为 now，
        // 这里显式覆写以便归属到昨天的桶）。
        let actor = ActorContext {
            tg_user_id: Some(user),
            identity_source: IdentitySource::TelegramCallback,
            bot_id: 1,
            bot_username: bot.clone(),
            chat_id: Some(-100),
            chat_type: ChatKind::Supergroup,
            entry_kind: EntryKind::BotPrivate,
            display_name: "m14".to_string(),
        };
        let trace = TrafficRef {
            traffic_token: None,
            search_task_id: None,
            order_id: None,
            campaign_id: None,
        };
        // dedupe_key 固定到 (bot, user) → 重跑同一个用例不会把昨天的计数累加。
        let mut impression = TrafficEvent::new(TRAFFIC_EVENT_IMPRESSION, &actor, &trace)
            .with_dedupe(format!("m14:growth:{bot}:{user}"));
        impression.occurred_at = Some(stamp);
        impression.received_at = impression.occurred_at;
        store.record_traffic_events(&[impression]).await.unwrap();

        let rows = store.bot_daily_growth(&bot, 3).await.unwrap();
        assert_eq!(rows.len(), 3, "[{name}] days=3 must yield exactly 3 buckets");
        let today_day = beijing_day(Utc::now()).format("%Y-%m-%d").to_string();
        let first = rows.first().expect("first bucket").day.clone();
        let last = rows.last().expect("last bucket").day.clone();
        assert!(
            first < last && last == today_day,
            "[{name}] buckets must be ascending and end on today ({today_day}), got {first}..{last}"
        );
        assert!(
            rows.iter().all(|r| r.day.len() == 10),
            "[{name}] day must be YYYY-MM-DD"
        );

        let y = rows
            .iter()
            .find(|r| r.day == yesterday)
            .unwrap_or_else(|| panic!("[{name}] yesterday bucket {yesterday} missing"));
        assert_eq!(
            y.search_tasks, 1,
            "[{name}] 30h-old task must land on the Beijing calendar day {yesterday}"
        );
        assert_eq!(
            y.active_users, 1,
            "[{name}] the single tg_user_id counts as one active user on {yesterday}"
        );
        assert_eq!(
            y.impressions, 1,
            "[{name}] impression event must land on the same Beijing calendar day"
        );
        assert_eq!(y.clicks, 0, "[{name}] no clicks recorded");

        // bot_username 大小写/@ 前缀归一化：换一种写法查同一个 bot，结果必须一致。
        let upper = store
            .bot_daily_growth(&format!("@{}", bot.to_uppercase()), 3)
            .await
            .unwrap();
        assert_eq!(
            upper.iter().map(|r| (r.day.clone(), r.search_tasks)).collect::<Vec<_>>(),
            rows.iter().map(|r| (r.day.clone(), r.search_tasks)).collect::<Vec<_>>(),
            "[{name}] bot_username must be normalised (case + @ prefix)"
        );
    }
}

// ---------------------------------------------------------------------------
// 控制中心 P2：console_daily_stats + FinanceSummary 两个广告待办计数
// ---------------------------------------------------------------------------

/// 控制中心日序列：`days` 个北京时间自然日、升序、连续、缺失补零；
/// 搜索/用户/零结果/耗时/新增/消耗/充值都落到正确的日桶。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn console_daily_stats_are_beijing_continuous_and_bucketed() {
    for (name, store) in backends().await {
        let uid_a = uid();
        let uid_b = uid();
        let bot = format!("p2bot{}", uid() % 100_000);
        let today = beijing_day(Utc::now());

        store
            .record_search_log(&SearchLogRecord { tg_user_id: Some(uid_a), source_group_id: None, bot_username: &bot, query: "p2 zero", category: "all", result_count: 0, latency_ms: 10, chat_type: "private" })
            .await
            .unwrap();
        store
            .record_search_log(&SearchLogRecord { tg_user_id: Some(uid_b), source_group_id: None, bot_username: &bot, query: "p2 hit", category: "all", result_count: 3, latency_ms: 20, chat_type: "private" })
            .await
            .unwrap();

        let rows = store.console_daily_stats(7).await.unwrap();
        assert_eq!(rows.len(), 7, "[{name}] must return exactly `days` buckets");
        assert!(
            rows.windows(2).all(|w| w[0].day < w[1].day),
            "[{name}] buckets must be ascending and unique"
        );
        assert_eq!(
            rows.last().unwrap().day,
            today.format("%Y-%m-%d").to_string(),
            "[{name}] last bucket must be today (Beijing)"
        );
        assert_eq!(
            rows[0].day,
            (today - Duration::days(6)).format("%Y-%m-%d").to_string(),
            "[{name}] first bucket must be today-6"
        );

        let t = rows.last().unwrap();
        assert!(t.searches >= 2, "[{name}] today searches = {} (want >= 2)", t.searches);
        assert!(t.zero_results >= 1, "[{name}] today zero_results = {}", t.zero_results);
        assert!(t.search_users >= 2, "[{name}] today search_users = {}", t.search_users);
        assert!(
            t.new_users >= 2,
            "[{name}] today new_users = {} (uid_a/uid_b first seen today)",
            t.new_users
        );
        // P95：后端必须真的算出分位数（不是默认 0），且 P95 >= 平均耗时。
        // 不断言具体区间 —— 共享 PG 库里可能有其它测试写进来的当天样本。
        assert!(
            t.p95_latency_ms > 0.0,
            "[{name}] today p95_latency_ms = {} (must be populated, not default 0)",
            t.p95_latency_ms
        );
        assert!(
            t.p95_latency_ms >= t.avg_latency_ms,
            "[{name}] p95 ({}) must be >= avg ({})",
            t.p95_latency_ms,
            t.avg_latency_ms
        );

        // 日桶必须是北京自然日：today 是 beijing_day(Utc::now())，与后端 SQL 的
        // `(NOW() AT TIME ZONE 'Asia/Shanghai')::date` / memory 的 beijing_day 同一口径。
        // （若按 UTC 切，跨北京零点的记录会被归到昨天，today 桶会缺数据。）

        // 资金：充值 + 广告消耗落到今天桶。
        let spend_owner = uid();
        store
            .credit_ad_wallet(spend_owner, 5_000, &format!("p2dep:{spend_owner}"), "P2 deposit")
            .await
            .unwrap();
        let after_dep = store.console_daily_stats(1).await.unwrap();
        assert_eq!(after_dep.len(), 1, "[{name}] days=1 returns only today");
        assert!(
            after_dep[0].recharged_cents >= 5_000,
            "[{name}] today recharged = {} (want >= 5000)",
            after_dep[0].recharged_cents
        );
    }
}

/// 广告待办：`dispatching`（待投放确认）与 `delivery_issue`（投放异常）分别计数，
/// 且与 `pending_ad_reviews` 互不混淆。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn finance_summary_counts_dispatch_and_delivery_issue_orders() {
    for (name, store) in backends().await {
        let owner = uid();
        let chat_id = -1_000_000_000_000i64 - (uid() % 900_000_000_000);
        store
            .credit_ad_wallet(owner, 10_000, &format!("p2adw:{owner}"), "P2 ad wallet")
            .await
            .unwrap();
        let slot = add_slot(&store, AD_KIND_CHANNEL_AD, 1_000, &chat_id.to_string(), 0).await;

        // 订单 1：审核通过 → 外部广告进 dispatching。
        let o1 = store
            .create_ad_order(owner, &order_draft(slot.id, &format!("p2disp:{owner}")))
            .await
            .unwrap();
        store.pay_ad_order(o1.id, owner).await.unwrap();
        let reviewed = store.review_ad_order(o1.id, true, "ok").await.unwrap().unwrap();
        assert_eq!(reviewed.status, AD_ORDER_DISPATCHING, "[{name}]");

        let f = store.finance_summary().await.unwrap();
        assert_eq!(f.pending_ad_dispatch, 1, "[{name}] pending_ad_dispatch");
        assert_eq!(f.ad_delivery_issues, 0, "[{name}] ad_delivery_issues");

        // 标记投放异常 → dispatching 减少、delivery_issue 增加。
        let issue = store
            .mark_ad_order_delivery_issue(o1.id, "bot not admin")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(issue.status, AD_ORDER_DELIVERY_ISSUE, "[{name}]");
        let f = store.finance_summary().await.unwrap();
        assert_eq!(f.pending_ad_dispatch, 0, "[{name}] after issue dispatch");
        assert_eq!(f.ad_delivery_issues, 1, "[{name}] after issue delivery_issue");

        // 订单 2：仍在 pending_review → 只计入 pending_ad_reviews，不计入两个新字段。
        let o2 = store
            .create_ad_order(owner, &order_draft(slot.id, &format!("p2rev:{owner}")))
            .await
            .unwrap();
        store.pay_ad_order(o2.id, owner).await.unwrap();
        let f = store.finance_summary().await.unwrap();
        assert!(
            f.pending_ad_reviews >= 1,
            "[{name}] pending_ad_reviews = {} (want >= 1)",
            f.pending_ad_reviews
        );
        assert_eq!(f.pending_ad_dispatch, 0, "[{name}] pending_review must not count as dispatch");
        assert_eq!(f.ad_delivery_issues, 1, "[{name}] delivery_issue count must stay 1");
    }
}

// ---------------------------------------------------------------------------
// peer_daily_stats / peer_window_stats：searches 双后端一致 + 日桶按北京时间
// ---------------------------------------------------------------------------

/// 这两项统计此前在 memory 侧只数了 `indexed_documents`，**完全没数 `search_logs` 的 searches**，
/// 而 PG 侧有第二段 SQL 按 `source_group_id` 聚合 —— 同一个 peer 在内存后端 searches 永远是 0。
/// 同时两侧的日桶都是 UTC 自然日，与全项目「今日 = 北京时间自然日」的口径不一致。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn peer_stats_count_searches_on_both_backends() {
    for (name, store) in backends().await {
        let suffix = uid();
        let peer_id = -(8_000_000_000i64 + (suffix % 900_000_000));
        store
            .upsert_peer(&peer(peer_id, &format!("Pstats{suffix}"), &format!("P统计{suffix}")))
            .await
            .unwrap();

        // 3 条带 source_group_id 的搜索记录 → searches 应计 3。
        for i in 0..3 {
            store
                .record_search_log_ext(&SearchLogRecordExt {
                    tg_user_id: Some(900_000_000_000i64 + suffix % 1000),
                    source_group_id: Some(peer_id),
                    bot_username: "test_bot",
                    query: &format!("pstats query {i}"),
                    category: "all",
                    result_count: 1,
                    latency_ms: 10,
                    chat_type: "group",
                    branch: "all",
                    bot_profile: "full_access",
                    section: "own",
                    result_source: "own",
                    search_task_id: Some(880_000_000_000i64 + suffix % 1_000_000 + i),
                })
                .await
                .unwrap();
        }
        // 别人的搜索记录（source_group_id = None）不得计入。
        store
            .record_search_log_ext(&SearchLogRecordExt {
                tg_user_id: Some(900_000_000_000i64 + suffix % 1000),
                source_group_id: None,
                bot_username: "test_bot",
                query: "pstats unrelated",
                category: "all",
                result_count: 0,
                latency_ms: 10,
                chat_type: "private",
                branch: "all",
                bot_profile: "full_access",
                section: "own",
                result_source: "own",
                search_task_id: Some(870_000_000_000i64 + suffix % 1_000_000),
            })
            .await
            .unwrap();

        let win = store
            .peer_window_stats(&[peer_id], 7)
            .await
            .unwrap()
            .get(&peer_id)
            .cloned()
            .unwrap_or_default();
        assert_eq!(
            win.searches, 3,
            "[{name}] peer_window_stats.searches must count search_logs by source_group_id"
        );

        let daily = store
            .peer_daily_stats(&[peer_id], 7)
            .await
            .unwrap()
            .remove(&peer_id)
            .unwrap_or_default();
        let total_searches: i64 = daily.iter().map(|d| d.searches).sum();
        assert_eq!(
            total_searches, 3,
            "[{name}] peer_daily_stats must count searches into per-day buckets too"
        );
        // 日桶按北京时间：今天（UTC+8）那天的桶里应有这 3 条。
        let today = beijing_day(Utc::now());
        let today_searches: i64 = daily
            .iter()
            .filter(|d| d.day == today)
            .map(|d| d.searches)
            .sum();
        assert_eq!(
            today_searches, 3,
            "[{name}] searches must land in today's Beijing-time bucket (got buckets {:?})",
            daily.iter().map(|d| (d.day, d.searches)).collect::<Vec<_>>()
        );
    }
}

// ---------------------------------------------------------------------------
// C-4（TD-005）：群组榜「今日消息数」真实计数（group_events 的 msg:* 事件）
// ---------------------------------------------------------------------------

/// 只数 `msg:*` 事件；`since` 之前的事件、未给出的 chat、其它种类 event_key 都不算。
/// 双后端同一套断言（PG 侧 `event_key LIKE 'msg:%' AND created_at >= $2`）。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn count_group_messages_since_counts_only_msg_events_after_cutoff() {
    for (name, store) in backends().await {
        let chat_a = -uid();
        let chat_b = -uid();
        let since = Utc::now() - Duration::minutes(1);

        // 去重语义：同一条消息只记一次（重复投递不会把计数抬高）。
        assert!(store.mark_group_event_once("bot", chat_a, "msg:1").await.unwrap());
        assert!(!store.mark_group_event_once("bot", chat_a, "msg:1").await.unwrap());

        // chat_a 消息 + 一个非消息事件（欢迎/验证）；chat_b 一条消息。
        assert!(store.mark_group_event_once("bot", chat_a, "msg:2").await.unwrap());
        assert!(store.mark_group_event_once("bot", chat_a, "msg:3").await.unwrap());
        assert!(store.mark_group_event_once("bot", chat_a, "welcome:1").await.unwrap());
        assert!(store.mark_group_event_once("bot", chat_b, "msg:9").await.unwrap());
        // 别的 chat 的 msg 事件（不在查询列表里）不算进来。
        let chat_c = -uid();
        assert!(store.mark_group_event_once("bot", chat_c, "msg:7").await.unwrap());

        let counts = store
            .count_group_messages_since(&[chat_a, chat_b], since)
            .await
            .unwrap();
        // 三条 msg 事件都落在 cutoff 之后（插入即 now）；非 msg 事件被排除、无关 chat 不在结果里。
        assert_eq!(
            counts.get(&chat_a).copied().unwrap_or(0),
            3,
            "[{name}] chat_a counts msg events only (msg:1..3), excludes welcome:1"
        );
        assert_eq!(
            counts.get(&chat_b).copied().unwrap_or(0),
            1,
            "[{name}] chat_b has exactly one msg event"
        );
        assert!(
            !counts.contains_key(&chat_c),
            "[{name}] chat outside the requested list is not returned"
        );

        // 未来 cutoff → 一律 0（没有事件晚于未来时间）。
        let future = Utc::now() + Duration::hours(1);
        let none = store
            .count_group_messages_since(&[chat_a, chat_b], future)
            .await
            .unwrap();
        assert_eq!(
            none.get(&chat_a).copied().unwrap_or(0),
            0,
            "[{name}] cutoff in the future yields no messages"
        );
        // 空列表不查询、返回空。
        assert!(store.count_group_messages_since(&[], since).await.unwrap().is_empty());
    }
}
