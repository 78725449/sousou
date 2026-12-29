//! 内存存储后端：结构体、构造与通用 helper（测试 / 无 PG 环境用）。
//!
//! §3.3 域型布局：按域的 trait 实现各自在 `memory/<域>.rs`（与 `pg/` 同名、同序、同构）；
//! demo 播种在 `memory/seed.rs`，搜索日志在 `memory/settings.rs`。

use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use dashmap::DashMap;
use parking_lot::RwLock;
use crate::LedgerSrcRow;
use sousou_core::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};

// 按概念拆出的子模块（§5.3 T1）：demo 播种
mod seed;

use settings::MemSearchLog;

pub struct MemoryStorage {
    user_adult: DashMap<i64, (u64, u64)>,
    peers: DashMap<i64, TgPeer>,
    peer_categories: DashMap<i64, Option<i64>>,
    peer_hot_categories: DashMap<i64, Option<i64>>,
    docs: DashMap<String, IndexedDocument>,
    edges: RwLock<HashMap<(i64, i64, EdgeKind), f64>>,
    user_clicks: DashMap<i64, HashMap<DocKind, u64>>,
    user_queries: DashMap<i64, Vec<String>>,
    crawl_queue: RwLock<Vec<CrawlQueueRow>>,
    crawl_checkpoints: DashMap<String, CrawlCheckpoint>,
    crawl_sync_changes: RwLock<Vec<CrawlSyncChange>>,
    next_crawl_sync_change_id: AtomicI64,
    publish_locks: parking_lot::Mutex<HashMap<String, PublishLock>>,
    publish_fence: AtomicI64,
    ingest_metrics: parking_lot::Mutex<IngestMetrics>,
    seen_targets: DashMap<String, bool>,
    accounts: DashMap<String, CrawlerAccount>,
    rate_limit_budgets: RwLock<HashMap<String, RateLimitBudget>>,
    blacklist: RwLock<Vec<(i64, String, String, String)>>,
    groups: DashMap<i64, GroupSettings>,
    ads: DashMap<i64, AdCampaign>,
    wallets: DashMap<i64, WalletAccount>,
    seen_txs: DashMap<String, bool>,
    next_id: AtomicI64,
    /// 北京自然日（UTC+8）的搜索数：`(日期, 当日计数)`，跨天自动归零。
    queries_today: parking_lot::Mutex<(NaiveDate, u64)>,
    // --- admin console state ---
    /// Serializes every multi-step balance mutation (no awaits are held across it).
    money_lock: parking_lot::Mutex<()>,
    /// campaign id -> (spend day, sub-cent remainder in millicents)
    ad_billing: DashMap<i64, (NaiveDate, i32)>,
    ledger: RwLock<Vec<WalletTransaction>>,
    withdrawals: RwLock<Vec<WithdrawalRequest>>,
    reports: RwLock<Vec<ContentReport>>,
    settings: DashMap<String, serde_json::Value>,
    audit: RwLock<Vec<AdminAuditEntry>>,
    search_logs: RwLock<Vec<MemSearchLog>>,
    crawl_finished_at: DashMap<String, DateTime<Utc>>,
    peer_reviews: DashMap<i64, PeerReview>,
    payment_orders: DashMap<String, PaymentOrder>,
    categories: RwLock<Vec<Category>>,
    hot_categories: RwLock<Vec<HotCategory>>,
    hot_keyword_meta: RwLock<HashMap<String, HotKeywordMeta>>,
    facets: RwLock<Vec<Facet>>,
    quick_filters: RwLock<Vec<QuickFilter>>,
    keywords: RwLock<Vec<Keyword>>,
    keyword_targets: RwLock<Vec<KeywordTarget>>,
    discovery_links: RwLock<Vec<DiscoveryLink>>,
    collector_nodes: RwLock<Vec<CollectorNode>>,
    /// Menu = brand：一个菜单 = 一个品牌（`menus` 行），按 id ASC 即创建顺序。
    menus: RwLock<Vec<Menu>>,
    /// `menu_revisions` 行（按 menu_id 归属，version_no 在同一 menu 内递增）。
    menu_revisions: RwLock<Vec<MenuRevision>>,
    /// `bot_menu_bindings` 行：归一化后的 bot_username -> menu_id。
    bot_menu_bindings: RwLock<HashMap<String, i64>>,
    /// 「命令是主体」五张表（docs/command-subject-contract.md §5）。
    copy_overrides: RwLock<Vec<sousou_core::flow::CopyOverride>>,
    nav_buttons: RwLock<Vec<sousou_core::flow::NavButton>>,
    flow_entries: RwLock<Vec<sousou_core::flow::FlowEntry>>,
    flow_revisions: RwLock<Vec<sousou_core::flow::FlowRevision>>,
    flow_sessions: RwLock<Vec<sousou_core::flow::FlowSession>>,
    ranking_defs: RwLock<Vec<RankingDef>>,
    ranking_snapshots: RwLock<HashMap<String, RankingSnapshot>>,
    ranking_entries: RwLock<Vec<RankingEntry>>,
    admission_reviews: RwLock<Vec<AdmissionReview>>,
    user_bans: RwLock<Vec<UserBan>>,
    search_tasks: RwLock<Vec<SearchTask>>,
    traffic_tokens: RwLock<HashMap<String, TrafficToken>>,
    traffic_events: RwLock<Vec<TrafficEvent>>,
    bot_jobs: RwLock<Vec<BotJob>>,
    /// (bot_username, chat_id, event_key) → 首次记录时间（`created_at` 对齐 PG 侧）。
    group_events: RwLock<HashMap<(String, i64, String), DateTime<Utc>>>,
    bot_instances: RwLock<Vec<BotInstance>>,
    referrals: RwLock<HashMap<i64, Referral>>,
    ad_slots: RwLock<Vec<AdSlot>>,
    ad_orders: RwLock<Vec<AdOrder>>,
    ad_inventory_reminders: DashMap<(i64, String), DateTime<Utc>>,
    user_profiles: DashMap<i64, TgUserProfile>,
    user_preferences: DashMap<i64, UserPreference>,
    user_sessions: RwLock<HashMap<(i64, String), UserSession>>,
    annotations: RwLock<Vec<Annotation>>,
    shared_index_catalogs: RwLock<HashMap<(String, String), IndexCatalog>>,
    adapter_health: RwLock<HashMap<String, AdapterHealth>>,
}

#[derive(Clone)]
struct CrawlQueueRow {
    id: i64,
    task: CrawlTask,
    state: String,
    owner_node: Option<String>,
    lease_until: Option<DateTime<Utc>>,
    attempts: i32,
}

fn crawl_target_key(target: &str) -> String {
    target.trim().to_ascii_lowercase()
}

/// 0066 §9.4：品牌名撞唯一时的固定错误文本（PG 与 memory 一致，后台映射 400「品牌名已存在」）。
const DUPLICATE_BRAND_NAME: &str = "duplicate brand_name";

impl Default for MemoryStorage {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryStorage {
    pub fn new() -> Self {
        let ranking_defs: Vec<RankingDef> = [
            ("newcomer", "新秀榜", "newcomer"),
            ("group", "群组榜", "group"),
            ("channel", "频道榜", "channel"),
            ("video", "内容榜", "video"),
        ]
        .into_iter()
        .map(|(key, title, branch)| RankingDef {
            key: key.to_string(),
            title: title.to_string(),
            metric: "manual".to_string(),
            filter: serde_json::json!({ "branch": branch }),
            limit_n: 20,
            enabled: true,
        })
        .collect();
        let hot_categories: Vec<HotCategory> = sousou_core::discover::builtin_category_specs()
            .into_iter()
            .enumerate()
            .map(|(i, d)| HotCategory {
                id: (i + 1) as i64,
                slug: format!("hot-{:02}", i + 1),
                emoji: d.emoji,
                name: d.name,
                // 分类关键词只能来自实际搜索命中，不再播种词表。
                keywords: Vec::new(),
                sort: ((i + 1) * 10) as i32,
                enabled: true,
            })
            .collect();
        let store = Self {
            peers: DashMap::new(),
            peer_categories: DashMap::new(),
            peer_hot_categories: DashMap::new(),
            docs: DashMap::new(),
            edges: RwLock::new(HashMap::new()),
            user_clicks: DashMap::new(),
            user_adult: DashMap::new(),
            user_queries: DashMap::new(),
            crawl_queue: RwLock::new(Vec::new()),
            crawl_checkpoints: DashMap::new(),
            crawl_sync_changes: RwLock::new(Vec::new()),
            next_crawl_sync_change_id: AtomicI64::new(1),
            publish_locks: parking_lot::Mutex::new(HashMap::new()),
            publish_fence: AtomicI64::new(1),
            ingest_metrics: parking_lot::Mutex::new(IngestMetrics::default()),
            seen_targets: DashMap::new(),
            accounts: DashMap::new(),
            rate_limit_budgets: RwLock::new(HashMap::new()),
            blacklist: RwLock::new(Vec::new()),
            groups: DashMap::new(),
            ads: DashMap::new(),
            wallets: DashMap::new(),
            seen_txs: DashMap::new(),
            next_id: AtomicI64::new(1),
            queries_today: parking_lot::Mutex::new((Self::today(), 0)),
            money_lock: parking_lot::Mutex::new(()),
            ad_billing: DashMap::new(),
            ledger: RwLock::new(Vec::new()),
            withdrawals: RwLock::new(Vec::new()),
            reports: RwLock::new(Vec::new()),
            settings: DashMap::new(),
            audit: RwLock::new(Vec::new()),
            search_logs: RwLock::new(Vec::new()),
            crawl_finished_at: DashMap::new(),
            peer_reviews: DashMap::new(),
            payment_orders: DashMap::new(),
            categories: RwLock::new(Vec::new()),
            hot_categories: RwLock::new(hot_categories),
            hot_keyword_meta: RwLock::new(HashMap::new()),
            facets: RwLock::new(Vec::new()),
            quick_filters: RwLock::new(Vec::new()),
            keywords: RwLock::new(Vec::new()),
            keyword_targets: RwLock::new(Vec::new()),
            discovery_links: RwLock::new(Vec::new()),
            collector_nodes: RwLock::new(Vec::new()),
            menus: RwLock::new(Vec::new()),
            menu_revisions: RwLock::new(Vec::new()),
            bot_menu_bindings: RwLock::new(HashMap::new()),
            copy_overrides: RwLock::new(Vec::new()),
            nav_buttons: RwLock::new(Vec::new()),
            flow_entries: RwLock::new(Vec::new()),
            flow_revisions: RwLock::new(Vec::new()),
            flow_sessions: RwLock::new(Vec::new()),
            ranking_defs: RwLock::new(ranking_defs),
            ranking_snapshots: RwLock::new(HashMap::new()),
            ranking_entries: RwLock::new(Vec::new()),
            admission_reviews: RwLock::new(Vec::new()),
            user_bans: RwLock::new(Vec::new()),
            search_tasks: RwLock::new(Vec::new()),
            traffic_tokens: RwLock::new(HashMap::new()),
            traffic_events: RwLock::new(Vec::new()),
            bot_jobs: RwLock::new(Vec::new()),
            group_events: RwLock::new(HashMap::new()),
            bot_instances: RwLock::new(Vec::new()),
            referrals: RwLock::new(HashMap::new()),
            ad_slots: RwLock::new(default_ad_slots()),
            ad_orders: RwLock::new(Vec::new()),
            ad_inventory_reminders: DashMap::new(),
            user_profiles: DashMap::new(),
            user_preferences: DashMap::new(),
            user_sessions: RwLock::new(HashMap::new()),
            annotations: RwLock::new(Vec::new()),
            shared_index_catalogs: RwLock::new(HashMap::new()),
            adapter_health: RwLock::new(HashMap::new()),
        };
        store.seed_demo_submissions();
        store
    }

    /// 北京自然日（UTC+8），与 SQL 侧 `(NOW() AT TIME ZONE 'Asia/Shanghai')::date` 对齐。
    fn today() -> NaiveDate {
        beijing_day(Utc::now())
    }

    /// Spend counted against today's budget (0 once the stored spend day is past).
    fn effective_spent_today(&self, ad: &AdCampaign) -> i32 {
        match self.ad_billing.get(&ad.id) {
            Some(b) if b.0 == Self::today() => ad.spent_today_cents,
            Some(_) => 0,
            None => ad.spent_today_cents,
        }
    }

    fn with_effective_spend(&self, ad: &AdCampaign) -> AdCampaign {
        let mut out = ad.clone();
        out.spent_today_cents = self.effective_spent_today(ad);
        out
    }

    /// Appends a ledger row; false when `tx_id` was already recorded. Caller holds `money_lock`.
    fn push_ledger(
        &self,
        tx_id: &str,
        tg_user_id: i64,
        tx_kind: &str,
        balance: BalanceKind,
        amount_cents: i64,
        memo: &str,
    ) -> bool {
        self.push_ledger_src(&LedgerSrcRow {
            tx_id,
            tg_user_id,
            tx_kind,
            balance,
            amount_cents,
            memo,
            source_ref: "",
            earning_day: None,
        })
    }

    fn push_ledger_src(&self, row: &crate::LedgerSrcRow<'_>) -> bool {
        let LedgerSrcRow {
            tx_id,
            tg_user_id,
            tx_kind,
            balance,
            amount_cents,
            memo,
            source_ref,
            earning_day,
        } = row;
        if self.seen_txs.insert(tx_id.to_string(), true).is_some() {
            return false;
        }
        self.ledger.write().push(WalletTransaction {
            tx_id: tx_id.to_string(),
            tg_user_id: *tg_user_id,
            tx_kind: tx_kind.to_string(),
            amount_cents: *amount_cents,
            balance_kind: balance.as_str().to_string(),
            memo: memo.to_string(),
            source_ref: source_ref.to_string(),
            earning_day: *earning_day,
            created_at: Utc::now(),
        });
        true
    }

    /// Adds to an aggregated ledger row (created on first use). Caller holds `money_lock`.
    fn bump_ledger(&self, tx_id: &str, tg_user_id: i64, tx_kind: &str, balance: BalanceKind, delta: i64, memo: &str) {
        let mut ledger = self.ledger.write();
        if let Some(row) = ledger.iter_mut().find(|t| t.tx_id == tx_id) {
            row.amount_cents += delta;
            return;
        }
        self.seen_txs.insert(tx_id.to_string(), true);
        ledger.push(WalletTransaction {
            tx_id: tx_id.to_string(),
            tg_user_id,
            tx_kind: tx_kind.to_string(),
            amount_cents: delta,
            balance_kind: balance.as_str().to_string(),
            memo: memo.to_string(),
            source_ref: String::new(),
            earning_day: None,
            created_at: Utc::now(),
        });
    }

    /// Refunds a prepaid ad order to the owner's ad wallet (idempotent on ledger tx_id).
    fn refund_ad_order_wallet(&self, order: &AdOrder) -> bool {
        if order.price_cents <= 0 {
            return false;
        }
        let fresh = self.push_ledger(
            &format!("adorder:{}:refund", order.id),
            order.owner_tg_uid,
            "ad_refund",
            BalanceKind::Ad,
            order.price_cents,
            &format!("广告订单 #{} 退款", order.id),
        );
        if fresh {
            self.wallet_mut(order.owner_tg_uid).ad_balance_cents += order.price_cents;
        }
        fresh
    }

    fn wallet_mut(&self, tg_user_id: i64) -> dashmap::mapref::one::RefMut<'_, i64, WalletAccount> {
        self.wallets.entry(tg_user_id).or_insert_with(|| WalletAccount {
            tg_user_id,
            ..Default::default()
        })
    }
}


impl MemoryStorage {
    /// RI-03：任务租约围栏（task_id + owner + attempts + 未过期）。
    fn crawl_lease_valid(&self, lease: &TaskLease) -> bool {
        let now = Utc::now();
        let q = self.crawl_queue.read();
        q.iter().any(|row| {
            row.id == lease.task_id
                && row.state == "processing"
                && row.owner_node.as_deref() == Some(lease.owner_node.as_str())
                && row.attempts.max(0) as u32 == lease.attempts
                && row.lease_until.is_some_and(|until| until >= now)
        })
    }
}


// 按域拆分的子 trait 实现（§3.3 域型布局）
mod admission;
mod ads;
mod annotations;
mod bots;
mod catalog;
mod crawl;
mod earning;
mod hot;
mod menu;
mod command_flow;
mod moderation;
mod ops;
mod payments;
mod peers;
mod safety;
mod settings;
mod tasks;
mod traffic;
mod users;
mod wallet;

#[cfg(test)]
mod hot_window_storage_tests {
    use super::*;
    use chrono::Duration;
    use sousou_core::HotWindow;

    #[tokio::test]
    async fn ranking_entries_roundtrip_and_reorder() {
        let storage = MemoryStorage::new();
        let defs = storage.list_ranking_defs().await.unwrap();
        assert!(defs.iter().any(|d| d.key == "group"));
        let a = storage
            .upsert_ranking_entry(&RankingEntry {
                id: 0,
                def_key: "group".to_string(),
                target: "@a".to_string(),
                title: "A群".to_string(),
                kind: "group".to_string(),
                sort: 10,
                pinned: false,
                hidden: false,
                score: 0.0,
                meta: serde_json::json!({}),
            })
            .await
            .unwrap();
        let b = storage
            .upsert_ranking_entry(&RankingEntry {
                id: 0,
                def_key: "group".to_string(),
                target: "@b".to_string(),
                title: "B群".to_string(),
                kind: "group".to_string(),
                sort: 20,
                pinned: false,
                hidden: false,
                score: 0.0,
                meta: serde_json::json!({}),
            })
            .await
            .unwrap();
        let updated = storage.reorder_ranking_entries("group", &[b.id, a.id]).await.unwrap();
        assert_eq!(updated, 2);
        let rows = storage.list_ranking_entries("group").await.unwrap();
        assert_eq!(rows.first().map(|e| e.target.as_str()), Some("@b"));
        assert!(storage.delete_ranking_entry(a.id).await.unwrap());
        let rows = storage.list_ranking_entries("group").await.unwrap();
        assert_eq!(rows.len(), 1);
        assert!(!storage.delete_ranking_entry(a.id).await.unwrap());
    }

    #[tokio::test]
    async fn admission_review_roundtrip_and_approval() {
        let storage = MemoryStorage::new();
        storage.admission_reviews.write().clear();
        let pending = storage
            .upsert_admission_review(&AdmissionReview {
                id: 0,
                chat_id: -100123,
                chat_username: Some("demo_channel".to_string()),
                chat_title: "演示频道".to_string(),
                kind: "channel".to_string(),
                origin: "user_submit".to_string(),
                submitted_by: 42,
                member_count: 120,
                bot_admin: true,
                flow_status: "pending_review".to_string(),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(pending.flow_status, "pending_review");
        assert!(pending.tier.is_empty());
        let list = storage
            .list_admission_reviews(Some("pending_review"), Some("channel"), 10, 0)
            .await
            .unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].chat_id, -100123);

        let approved = storage
            .review_admission(pending.id, "approved", "F", "人工通过", 0, None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(approved.flow_status, "approved");
        assert_eq!(approved.tier, "F");
        assert!(approved.tier_since.is_some());
        let by_chat = storage
            .get_admission_review_by_chat(-100123)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(by_chat.flow_status, "approved");
        assert!(storage
            .list_admission_reviews(Some("pending_review"), None, 10, 0)
            .await
            .unwrap()
            .is_empty());

        let again = storage
            .upsert_admission_review(&AdmissionReview {
                id: 0,
                chat_id: -100123,
                chat_username: Some("demo_channel".to_string()),
                chat_title: "演示频道".to_string(),
                kind: "channel".to_string(),
                origin: "user_submit".to_string(),
                submitted_by: 42,
                member_count: 130,
                bot_admin: true,
                flow_status: "pending_review".to_string(),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(again.flow_status, "pending_review");
        assert!(again.reviewed_by.is_none());
        assert!(again.tier.is_empty());
    }

    #[tokio::test]
    async fn search_users_are_aggregated_by_recent_activity() {
        let storage = MemoryStorage::new();
        for (q, uid) in [("rust", 42i64), ("web3", 42i64), ("python", 7i64)] {
            storage
                .record_search_log(&SearchLogRecord { tg_user_id: Some(uid), source_group_id: None, bot_username: "bot", query: q, category: "all", result_count: 1, latency_ms: 1, chat_type: "private" })
                .await
                .unwrap();
        }
        storage
            .record_search_log(&SearchLogRecord { tg_user_id: None, source_group_id: None, bot_username: "bot", query: "anonymous", category: "all", result_count: 1, latency_ms: 1, chat_type: "private" })
            .await
            .unwrap();
        let rows = storage.list_search_users(10).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].0, 7);
        assert_eq!(rows[1].0, 42);
        assert_eq!(rows[1].1, 2);
        let recent = storage.get_user_recent_queries(42, 10).await.unwrap();
        assert_eq!(recent, vec!["web3".to_string(), "rust".to_string()]);
    }

    #[tokio::test]
    async fn deleting_a_hot_category_leaves_no_reference() {
        let storage = MemoryStorage::new();
        let cats = storage.list_hot_categories().await.unwrap();
        let first = cats.first().unwrap().clone();
        storage
            .upsert_hot_keyword_meta(&HotKeywordMeta {
                keyword: "归类词".to_string(),
                category_id: Some(first.id),
                enabled: true,
                sort: 10,
            })
            .await
            .unwrap();
        assert!(storage.delete_hot_category(&first.slug).await.unwrap());
        let after = storage.list_hot_categories().await.unwrap();
        assert_eq!(after.len(), 26);
        assert!(!after.iter().any(|c| c.slug == first.slug));
        let meta = storage.list_hot_keyword_meta(10).await.unwrap();
        assert_eq!(meta[0].category_id, None);
        assert!(!storage.delete_hot_category(&first.slug).await.unwrap());
    }

    #[tokio::test]
    async fn hot_taxonomy_roundtrip_and_reorder() {
        let storage = MemoryStorage::new();
        let cats = storage.list_hot_categories().await.unwrap();
        assert_eq!(cats.len(), 27);
        assert_eq!(cats.first().map(|c| c.name.as_str()), Some("同城交友"));

        storage
            .upsert_hot_category(&HotCategory {
                id: 0,
                slug: "hot-custom".to_string(),
                emoji: "🧪".to_string(),
                name: "测试分类".to_string(),
                keywords: vec!["测试词".to_string()],
                sort: 260,
                enabled: true,
            })
            .await
            .unwrap();
        let cats2 = storage.list_hot_categories().await.unwrap();
        let custom = cats2.iter().find(|c| c.slug == "hot-custom").unwrap();
        assert_eq!(custom.name, "测试分类");

        let mut slugs: Vec<String> = cats2.iter().map(|c| c.slug.clone()).collect();
        slugs.swap(0, 1);
        let updated = storage.reorder_hot_categories(&slugs).await.unwrap();
        assert!(updated >= 27);
        let cats3 = storage.list_hot_categories().await.unwrap();
        assert_eq!(cats3.first().map(|c| c.slug.as_str()), Some(slugs[0].as_str()));

        storage
            .upsert_hot_keyword_meta(&HotKeywordMeta {
                keyword: "电影".to_string(),
                category_id: Some(custom.id),
                enabled: true,
                sort: 10,
            })
            .await
            .unwrap();
        let meta = storage.list_hot_keyword_meta(10).await.unwrap();
        assert_eq!(meta.first().map(|m| m.keyword.as_str()), Some("电影"));
        assert_eq!(meta.first().map(|m| m.sort), Some(10));
    }

    fn push_log(storage: &MemoryStorage, at: DateTime<Utc>, query: &str) {
        // 测试直接用字面量构造（不走 push_memory_search_log_* 路径），
        // 所以 R-25 扩展列也在这里补成空值。
        storage.search_logs.write().push(MemSearchLog {
            at,
            tg_user_id: None,
            bot_username: "bot".to_string(),
            query: query.to_string(),
            query_norm: normalize_keyword(query),
            search_task_id: None,
            result_count: 0,
            latency_ms: 0,
            source_group_id: None,
            category: String::new(),
            chat_type: String::new(),
            branch: String::new(),
            bot_profile: String::new(),
            section: String::new(),
            result_source: String::new(),
        });
    }

    #[tokio::test]
    async fn hot_keywords_respect_each_window_boundary() {
        let storage = MemoryStorage::new();
        let now = Utc::now();
        let (today_from, today_to) = HotWindow::Today.range(now);
        push_log(&storage, today_from + Duration::minutes(1), "今天词");
        push_log(&storage, today_from - Duration::minutes(1), "昨天词");
        push_log(&storage, today_from - Duration::days(1) - Duration::minutes(1), "前天词");
        push_log(&storage, today_from - Duration::days(5), "七天词");
        push_log(&storage, today_from + Duration::minutes(2), "   ");
        let (month_from, _) = HotWindow::Month.range(now);
        push_log(&storage, month_from - Duration::minutes(1), "上月词");

        let rows = storage.hot_keywords(today_from, today_to, 10).await.unwrap();
        assert!(rows.iter().any(|(k, c)| k == "今天词" && *c == 1));
        assert!(!rows.iter().any(|(k, _)| k == "昨天词"));
        assert!(!rows.iter().any(|(k, _)| k.trim().is_empty()));

        let (yf, yt) = HotWindow::Yesterday.range(now);
        let rows = storage.hot_keywords(yf, yt, 10).await.unwrap();
        assert_eq!(rows.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), vec!["昨天词"]);

        let (d3f, d3t) = HotWindow::ThreeDays.range(now);
        let rows = storage.hot_keywords(d3f, d3t, 10).await.unwrap();
        let keys: Vec<&str> = rows.iter().map(|(k, _)| k.as_str()).collect();
        assert!(keys.contains(&"今天词") && keys.contains(&"昨天词") && keys.contains(&"前天词"));
        assert!(!keys.contains(&"七天词"));

        let (d7f, d7t) = HotWindow::SevenDays.range(now);
        let rows = storage.hot_keywords(d7f, d7t, 10).await.unwrap();
        assert!(rows.iter().any(|(k, _)| k == "七天词"));

        let (mf, mt) = HotWindow::Month.range(now);
        let rows = storage.hot_keywords(mf, mt, 10).await.unwrap();
        assert!(rows.iter().any(|(k, _)| k == "今天词"));
        assert!(!rows.iter().any(|(k, _)| k == "上月词"));
    }

    #[tokio::test]
    async fn hot_keywords_sort_by_count_then_keyword_and_respect_limit() {
        let storage = MemoryStorage::new();
        let now = Utc::now();
        let (from, to) = HotWindow::Today.range(now);
        let at = from + Duration::minutes(5);
        push_log(&storage, at, "b");
        push_log(&storage, at, "a");
        push_log(&storage, at, "a");
        push_log(&storage, at, "c");
        push_log(&storage, at, "c");
        let rows = storage.hot_keywords(from, to, 2).await.unwrap();
        assert_eq!(rows, vec![("a".to_string(), 2), ("c".to_string(), 2)]);
    }

    #[tokio::test]
    async fn group_settings_are_listed_by_owner() {
        let storage = MemoryStorage::new();
        for (id, title, owner, kind) in [
            (-1001i64, "频道A", 42i64, "channel"),
            (-1002, "群组B", 42, "group"),
            (-1003, "别人的群", 43, "group"),
        ] {
            storage
                .upsert_group_settings(&GroupSettings {
                    chat_id: id,
                    chat_title: title.to_string(),
                    owner_tg_uid: owner,
                    chat_type: kind.to_string(),
                    ..Default::default()
                })
                .await
                .unwrap();
        }
        let mine = storage.list_group_settings_by_owner(42).await.unwrap();
        assert_eq!(mine.len(), 2);
        assert!(mine.iter().any(|g| g.chat_title == "频道A" && g.chat_type == "channel"));
        assert!(mine.iter().any(|g| g.chat_title == "群组B" && g.chat_type == "group"));
    }

    #[tokio::test]
    async fn search_task_lifecycle_events_and_rate_counts() {
        let storage = MemoryStorage::new();
        let task = storage
            .create_search_task(&SearchTask {
                keyword: "测试关键词".into(),
                tg_user_id: Some(42),
                chat_id: -1001,
                chat_title: "测试群".into(),
                entry_kind: "own_search_group".into(),
                bot_username: "bot".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(task.status, "running");
        assert!(task.expires_at.is_some());
        storage.set_search_task_token(task.id, "tok-1").await.unwrap();
        assert_eq!(
            storage.get_search_task_by_token("tok-1").await.unwrap().unwrap().id,
            task.id
        );
        storage
            .complete_search_task(task.id, "done", 3, 120, Some(55), "")
            .await
            .unwrap();
        storage
            .record_traffic_events(&[TrafficEvent {
                event_type: TRAFFIC_EVENT_CLICK.to_string(),
                search_task_id: Some(task.id),
                surface: "search_callback".to_string(),
                meta: serde_json::json!({"legacy_kind": "callback", "page": "2"}),
                ..TrafficEvent::default()
            }])
            .await
            .unwrap();
        let events = storage.list_search_task_events(task.id, 10).await.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].kind, "callback");
        let after = storage.get_search_task(task.id).await.unwrap().unwrap();
        assert_eq!(after.status, "done");
        assert_eq!(after.result_count, 3);
        assert_eq!(after.message_id, Some(55));
        assert_eq!(after.interaction_count, 1);
        assert_eq!(after.revision, 1);
        assert_eq!(
            storage.count_recent_search_tasks_by_user(42, Some(-1001), 60).await.unwrap(),
            1
        );
        assert_eq!(storage.count_recent_search_tasks_by_chat(-1001, 60).await.unwrap(), 1);
        let tasks = storage
            .list_search_tasks(Some("done"), Some("own_search_group"), Some("测试"), 10)
            .await
            .unwrap();
        assert_eq!(tasks.len(), 1);
    }

    #[tokio::test]
    async fn bot_jobs_lease_retry_and_dedupe() {
        let storage = MemoryStorage::new();
        let job = BotJob {
            bot_username: "bot".into(),
            chat_id: -1,
            job_kind: "delete_message".into(),
            dedupe_key: Some("delete:-1:10".into()),
            payload: serde_json::json!({"message_id": 10}),
            run_at: Utc::now() - Duration::seconds(1),
            ..Default::default()
        };
        let first = storage.enqueue_bot_job(&job).await.unwrap();
        let dup = storage.enqueue_bot_job(&job).await.unwrap();
        assert_eq!(first.id, dup.id);
        let claimed = storage.claim_due_bot_jobs("bot", "owner", 10, 60).await.unwrap();
        assert_eq!(claimed.len(), 1);
        assert_eq!(claimed[0].state, "processing");
        // S-1 租约围栏：非当前 lease owner 不能重排任务。
        assert!(!storage.retry_bot_job(first.id, "someone-else", 1).await.unwrap());
        assert!(storage.retry_bot_job(first.id, "owner", 1).await.unwrap());
        // 重排后 lease_owner 已清空，claim 看 run_at（+1s 才到期）→ 若要再领需先让时间过。
        // 这里直接验证「已释放租约」语义：此时 finish 因无租约 owner 必须被拒。
        assert!(!storage.finish_bot_job(first.id, "owner", "done", "").await.unwrap());
        // 重新 claim（将 run_at 视为到期由 claim 内部判断；这里 wait 1s 后重领，
        // 或者直接检查：过度到期的 claim 会拿到它）。
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        let again = storage.claim_due_bot_jobs("bot", "owner", 10, 60).await.unwrap();
        assert_eq!(again.len(), 1, "retried job should be claimable again");
        assert!(storage.finish_bot_job(first.id, "owner", "done", "").await.unwrap());
        assert!(storage.mark_group_event_once("bot", -1, "msg:1").await.unwrap());
        assert!(!storage.mark_group_event_once("bot", -1, "msg:1").await.unwrap());
    }
    #[tokio::test]
    async fn bot_instances_crud_and_profile_state() {
        let storage = MemoryStorage::new();
        let now = Utc::now();
        let inst = BotInstance {
            bot_username: "Sub_Test_Bot".into(),
            bot_id: Some(123456),
            owner_tg_uid: Some(42),
            bot_name: "搜搜小助手".into(),
            token_cipher: "v1:abc".into(),
            token_masked: "123456:***".into(),
            profile_mode: BotProfileMode::FullAccess,
            companion_bot_username: None,
            parent_bot_username: None,
            is_active: true,
            profile_aligned: true,
            profile_drift: vec![],
            revenue_enabled: true,
            last_profile_check_at: None,
            last_seen_at: None,
            total_queries: 0,
            created_at: now,
            updated_at: now,
        };
        let saved = storage.upsert_bot_instance(&inst).await.unwrap();
        assert_eq!(saved.bot_username, "Sub_Test_Bot");
        let got = storage.get_bot_instance("@sub_test_bot").await.unwrap().unwrap();
        assert_eq!(got.bot_id, Some(123456));
        assert_eq!(got.owner_tg_uid, Some(42));
        assert_eq!(
            storage.get_bot_instance_by_bot_id(123456).await.unwrap().unwrap().bot_username,
            "Sub_Test_Bot"
        );

        let mut next = got.clone();
        next.bot_name = "SouSou 小助手".into();
        next.total_queries = 999;
        let updated = storage.upsert_bot_instance(&next).await.unwrap();
        assert_eq!(updated.bot_name, "SouSou 小助手");
        assert_eq!(updated.total_queries, 0, "upsert must preserve existing quota counter");

        assert!(storage.set_bot_instance_active("sub_test_bot", false).await.unwrap());
        assert!(!storage.get_bot_instance("sub_test_bot").await.unwrap().unwrap().is_active);
        assert!(storage
            .set_bot_instance_profile_state("sub_test_bot", false, &["name".into()], false)
            .await
            .unwrap());
        let drifted = storage.get_bot_instance("sub_test_bot").await.unwrap().unwrap();
        assert!(!drifted.profile_aligned);
        assert_eq!(drifted.profile_drift, vec!["name".to_string()]);
        assert!(!drifted.revenue_enabled);
        assert!(drifted.last_profile_check_at.is_some());

        assert_eq!(storage.list_bot_instances().await.unwrap().len(), 1);
        assert!(storage.delete_bot_instance("@sub_test_bot").await.unwrap());
        assert!(storage.get_bot_instance("sub_test_bot").await.unwrap().is_none());
    }

}
