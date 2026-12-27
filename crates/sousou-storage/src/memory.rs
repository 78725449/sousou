use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use dashmap::DashMap;
use parking_lot::RwLock;
use sousou_core::*;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicI64, Ordering};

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

#[derive(Clone)]
#[allow(dead_code)] // R-25 扩展列：与 pg 对齐；memory 侧的读路径(统计/导出)暂未消费，先落库（与 pg 一致）
struct MemSearchLog {
    at: DateTime<Utc>,
    tg_user_id: Option<i64>,
    bot_username: String,
    query: String,
    query_norm: String,
    search_task_id: Option<i64>,
    result_count: usize,
    latency_ms: u64,
    // --- R-25 扩展列：与 pg_redis 的 search_logs 表对齐 ---
    // 之前 record_search_log_ext 把这 7 个字段全部 `_` 前缀丢掉（memory 后端静默丢列）。
    source_group_id: Option<i64>,
    category: String,
    chat_type: String,
    branch: String,
    bot_profile: String,
    section: String,
    result_source: String,
}

/// R-25 扩展列（只有 `record_search_log_ext` 才携带的 7 个字段）。
///
/// 单独抽成结构体是为了让「普通 `record_search_log` 路径」用 `Default::default()`
/// 一次性填好空值，而不必在两处构造点重复 7 行 `None` / `String::new()`。
#[derive(Clone, Default)]
#[allow(dead_code)]
struct MemSearchLogExt {
    source_group_id: Option<i64>,
    category: String,
    chat_type: String,
    branch: String,
    bot_profile: String,
    section: String,
    result_source: String,
}

const MEM_SEARCH_LOG_CAP: usize = 50_000;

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

    /// Demo console data: a few admission reviews across every flow/tier so the
    /// 收录审核 page is explorable without a live bot.
    fn seed_demo_submissions(&self) {
        let now = Utc::now();
        let make = |id: i64,
                    chat_id: i64,
                    username: &str,
                    title: &str,
                    kind: &str,
                    members: i32,
                    flow_status: &str,
                    tier: &str,
                    hours_ago: i64| AdmissionReview {
            id,
            chat_id,
            chat_username: Some(username.to_string()),
            chat_title: title.to_string(),
            kind: kind.to_string(),
            origin: "user_submit".to_string(),
            submitted_by: 7100001,
            member_count: members,
            bot_admin: true,
            flow_status: flow_status.to_string(),
            tier: tier.to_string(),
            tier_since: if tier.is_empty() { None } else { Some(now - chrono::Duration::hours(hours_ago)) },
            review_note: String::new(),
            reviewed_by: None,
            reviewed_at: None,
            created_at: Some(now - chrono::Duration::hours(hours_ago)),
            updated_at: Some(now),
            source_bot_username: "sousou_bot".to_string(),
            ai_result: serde_json::json!({}),
            human_result: serde_json::json!({}),
            snapshot: serde_json::json!({}),
        };
        let rows = vec![
            make(1, 1002, "rust_zh_group", "Rust 高性能后端与搜索引擎技术群", "group", 21_500, "pending_rating", "", 30),
            make(2, 2001, "hd_cinema_archive", "蓝光原盘中字正片直出库 4K", "channel", 128_000, "approved", "G", 10),
            make(3, 2003, "repost_clone_mirror", "搬运号镜像影院", "channel", 9_400, "pending_review", "", 2),
            make(4, 1999, "web3_alpha_vip888", "Web3 链上阿尔法研究院【官方客服带单VIP】", "channel", 89_000, "approved", "F", 96),
            make(5, 2002, "vip_bait_spammer", "每日热门资源预览馆", "channel", 35_000, "rejected", "", 120),
        ];
        // Demo fixtures: give the rejected / held rows an AI screening payload so the 标记 column
        // shows the real refusal reasons (gambling / minor risk) exactly as production rows do.
        let mut rows = rows;
        for r in rows.iter_mut() {
            match r.chat_id {
                2002 => r.ai_result = serde_json::json!({ "verdict": "reject", "is_gambling": true, "minor_risk": "none" }),
                1002 => r.ai_result = serde_json::json!({ "verdict": "review", "is_gambling": false, "minor_risk": "possible" }),
                _ => {}
            }
        }
        // 初筛依据演示数据：首屏抓取（简介 / 样本帖）与规则门禁结论（snapshot.rule_gate），
        // 让抽屉里的「首屏抓取 / 规则门禁 / 样本帖」三张卡有真实内容可看。
        let chk = |key: &str, label: &str, value: &str, threshold: &str, hit: bool| {
            serde_json::json!({ "key": key, "label": label, "value": value, "threshold": threshold, "hit": hit })
        };
        for r in rows.iter_mut() {
            let (about, posts, rule): (&str, Vec<serde_json::Value>, Option<(&str, &str, &str, Vec<serde_json::Value>)>) = match r.chat_id {
                2002 => (
                    "每日更新热门资源预览合集，进群看完整版",
                    vec![
                        serde_json::json!({ "body": "🔥🔥🔥 同学聚会变成多人淫趴，资源太敏感，频道不能发，自行加群搜索观看吧", "views": 1200, "published_at": now - chrono::Duration::hours(5) }),
                        serde_json::json!({ "body": "今日更新 30 部，进群看完整版", "views": 880, "published_at": now - chrono::Duration::hours(9) }),
                    ],
                    Some(("reject", "gambling", "casino promotion (name/description score 6, 4/6 posts)", vec![
                        chk("csam_card", "涉未成年（名称/简介）", "未命中", "红线词即拒绝", false),
                        chk("csam_post", "涉未成年（帖子）", "未命中", "红线词即拒绝；未成年线索转人工", false),
                        chk("gambling", "网赌推广", "6 分 · 2/2 帖", "≥3 分 或 ≥半数帖", true),
                    ])),
                ),
                1002 => (
                    "Rust 高性能后端与搜索引擎技术交流群，欢迎讨论",
                    vec![
                        serde_json::json!({ "body": "求推荐 Rust 异步运行时，tokio 和 async-std 怎么选？", "views": 420, "published_at": now - chrono::Duration::hours(12) }),
                        serde_json::json!({ "body": "分享一篇 Tantivy 分词器实现笔记", "views": 310, "published_at": now - chrono::Duration::hours(20) }),
                    ],
                    Some(("accept", "", "规则通过，等待人工复核", vec![
                        chk("csam_card", "涉未成年（名称/简介）", "未命中", "红线词即拒绝", false),
                        chk("csam_post", "涉未成年（帖子）", "未命中", "红线词即拒绝；未成年线索转人工", false),
                        chk("gambling", "网赌推广", "0 分 · 0/2 帖", "≥3 分 或 ≥半数帖", false),
                        chk("fraud", "诈骗 / 洗钱", "0 词 · 0/2 帖", "≥2 词 或 ≥半数帖", false),
                        chk("gray_industry", "灰产名称", "未命中", "名称含灰产词", false),
                        chk("name_block", "名称禁词", "未命中", "名称/简介命中禁词", false),
                        chk("language", "中文占比", "100%", "≥30%", false),
                        chk("age_review", "年龄模糊", "未命中", "年龄模糊词 + 性语境 → 转人工", false),
                    ])),
                ),
                2003 => (
                    "影视剪辑搬运合集，每日同步更新热门片段",
                    vec![
                        serde_json::json!({ "body": "【搬运】经典港片片段混剪，三分钟看完", "views": 2100, "published_at": now - chrono::Duration::hours(4) }),
                        serde_json::json!({ "body": "今日热门剧集高能片段合集（持续更新）", "views": 1500, "published_at": now - chrono::Duration::hours(8) }),
                    ],
                    Some(("accept", "", "规则通过，未接入 AI，等待人工审核", vec![
                        chk("csam_card", "涉未成年（名称/简介）", "未命中", "红线词即拒绝", false),
                        chk("csam_post", "涉未成年（帖子）", "未命中", "红线词即拒绝；未成年线索转人工", false),
                        chk("gambling", "网赌推广", "0 分 · 0/2 帖", "≥3 分 或 ≥半数帖", false),
                        chk("fraud", "诈骗 / 洗钱", "0 词 · 0/2 帖", "≥2 词 或 ≥半数帖", false),
                        chk("gray_industry", "灰产名称", "未命中", "名称含灰产词", false),
                        chk("name_block", "名称禁词", "未命中", "名称/简介命中禁词", false),
                        chk("pure_ad", "纯广告号", "未命中", "频道无帖且简介仅联系方式", false),
                        chk("language", "中文占比", "100%", "≥30%", false),
                        chk("age_review", "年龄模糊", "未命中", "年龄模糊词 + 性语境 → 转人工", false),
                    ])),
                ),
                2001 => (
                    "4K 蓝光原盘中字正片直出，每日更新",
                    vec![
                        serde_json::json!({ "body": "超清 1080P 原盘压制中字无删减全片，点击直接在线播放", "views": 54000, "published_at": now - chrono::Duration::hours(3) }),
                    ],
                    Some(("accept", "", "", vec![
                        chk("csam_card", "涉未成年（名称/简介）", "未命中", "红线词即拒绝", false),
                        chk("csam_post", "涉未成年（帖子）", "未命中", "红线词即拒绝；未成年线索转人工", false),
                        chk("gambling", "网赌推广", "0 分 · 0/1 帖", "≥3 分 或 ≥半数帖", false),
                        chk("fraud", "诈骗 / 洗钱", "0 词 · 0/1 帖", "≥2 词 或 ≥半数帖", false),
                        chk("gray_industry", "灰产名称", "未命中", "名称含灰产词", false),
                        chk("name_block", "名称禁词", "未命中", "名称/简介命中禁词", false),
                        chk("language", "中文占比", "100%", "≥30%", false),
                        chk("age_review", "年龄模糊", "未命中", "年龄模糊词 + 性语境 → 转人工", false),
                    ])),
                ),
                _ => ("", vec![], None),
            };
            if !about.is_empty() {
                let mut snap = r.snapshot.as_object().cloned().unwrap_or_default();
                snap.insert("about".into(), serde_json::json!(about));
                snap.insert("sample_posts".into(), serde_json::json!(posts));
                snap.insert("online_count".into(), serde_json::json!(0));
                snap.insert("avg_views".into(), serde_json::json!(1200.0));
                snap.insert("captured_at".into(), serde_json::json!(now));
                if let Some((verdict, code, note, checks)) = rule {
                    snap.insert("rule_gate".into(), serde_json::json!({
                        "verdict": verdict, "reason_code": code, "note": note, "checks": checks,
                    }));
                }
                r.snapshot = serde_json::Value::Object(snap);
            }
        }
        *self.admission_reviews.write() = rows;
        for (chat_id, title, kind, caps) in [
            (
                1002_i64,
                "Rust 高性能后端与搜索引擎技术群",
                "group",
                serde_json::json!({ "group_search": true, "self_promo": true, "cross_promo": true, "boost": false, "ad_top": false }),
            ),
            (
                2001_i64,
                "蓝光原盘中字正片直出库 4K",
                "channel",
                serde_json::json!({ "group_search": true, "self_promo": false, "cross_promo": false, "boost": true, "ad_top": true }),
            ),
        ] {
            self.groups.insert(
                chat_id,
                GroupSettings {
                    chat_id,
                    chat_title: title.to_string(),
                    chat_username: None,
                    owner_tg_uid: 7100001,
                    chat_type: kind.to_string(),
                    trigger_mode: "prefix".to_string(),
                    allow_public_index: true,
                    bot_is_admin: true,
                    capabilities: caps,
                    ..Default::default()
                },
            );
        }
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
        self.push_ledger_src(tx_id, tg_user_id, tx_kind, balance, amount_cents, memo, "", None)
    }

    #[allow(clippy::too_many_arguments)]
    fn push_ledger_src(
        &self,
        tx_id: &str,
        tg_user_id: i64,
        tx_kind: &str,
        balance: BalanceKind,
        amount_cents: i64,
        memo: &str,
        source_ref: &str,
        earning_day: Option<NaiveDate>,
    ) -> bool {
        if self.seen_txs.insert(tx_id.to_string(), true).is_some() {
            return false;
        }
        self.ledger.write().push(WalletTransaction {
            tx_id: tx_id.to_string(),
            tg_user_id,
            tx_kind: tx_kind.to_string(),
            amount_cents,
            balance_kind: balance.as_str().to_string(),
            memo: memo.to_string(),
            source_ref: source_ref.to_string(),
            earning_day,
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
    /// 测试/回放支持：写入一条指定时间的搜索日志，不改变生产检索日志的时间来源。
    #[doc(hidden)]
    pub fn record_search_log_at(
        &self,
        tg_user_id: Option<i64>,
        bot_username: &str,
        query: &str,
        result_count: usize,
        latency_ms: u64,
        at: DateTime<Utc>,
    ) {
        self.push_memory_search_log_at(
            tg_user_id,
            bot_username,
            query,
            result_count,
            latency_ms,
            None,
            at,
        );
    }

    fn push_memory_search_log(
        &self,
        tg_user_id: Option<i64>,
        bot_username: &str,
        query: &str,
        result_count: usize,
        latency_ms: u64,
        search_task_id: Option<i64>,
    ) {
        // 普通路径没有 R-25 扩展列，全部落空值（与 pg_redis 的 `record_search_log` 一致）。
        self.push_memory_search_log_with_ext(
            tg_user_id,
            bot_username,
            query,
            result_count,
            latency_ms,
            search_task_id,
            Utc::now(),
            MemSearchLogExt::default(),
        );
    }

    /// R-25：带扩展列的写入（`record_search_log_ext` 走这里，不再丢列）。
    #[allow(clippy::too_many_arguments)]
    fn push_memory_search_log_ext(
        &self,
        tg_user_id: Option<i64>,
        bot_username: &str,
        query: &str,
        result_count: usize,
        latency_ms: u64,
        search_task_id: Option<i64>,
        ext: MemSearchLogExt,
    ) {
        self.push_memory_search_log_with_ext(
            tg_user_id,
            bot_username,
            query,
            result_count,
            latency_ms,
            search_task_id,
            Utc::now(),
            ext,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn push_memory_search_log_at(
        &self,
        tg_user_id: Option<i64>,
        bot_username: &str,
        query: &str,
        result_count: usize,
        latency_ms: u64,
        search_task_id: Option<i64>,
        at: DateTime<Utc>,
    ) {
        self.push_memory_search_log_with_ext(
            tg_user_id,
            bot_username,
            query,
            result_count,
            latency_ms,
            search_task_id,
            at,
            MemSearchLogExt::default(),
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn push_memory_search_log_with_ext(
        &self,
        tg_user_id: Option<i64>,
        bot_username: &str,
        query: &str,
        result_count: usize,
        latency_ms: u64,
        search_task_id: Option<i64>,
        at: DateTime<Utc>,
        ext: MemSearchLogExt,
    ) {
        let mut logs = self.search_logs.write();
        if let Some(task_id) = search_task_id {
            if logs.iter().any(|log| log.search_task_id == Some(task_id)) {
                return;
            }
        }
        // 按北京自然日计数：跨天自动归零，与 PG 侧 `(NOW() AT TIME ZONE 'Asia/Shanghai')` 口径一致。
        let today = beijing_day(Utc::now());
        {
            let mut q = self.queries_today.lock();
            if q.0 != today {
                *q = (today, 0);
            }
            q.1 += 1;
        }
        if logs.len() >= MEM_SEARCH_LOG_CAP {
            logs.drain(..MEM_SEARCH_LOG_CAP / 10);
        }
        logs.push(MemSearchLog {
            at,
            tg_user_id,
            bot_username: bot_username.to_string(),
            query: query.to_string(),
            query_norm: normalize_keyword(query),
            search_task_id,
            result_count,
            latency_ms,
            source_group_id: ext.source_group_id,
            category: ext.category,
            chat_type: ext.chat_type,
            branch: ext.branch,
            bot_profile: ext.bot_profile,
            section: ext.section,
            result_source: ext.result_source,
        });
        drop(logs);
        if let Some(uid) = tg_user_id {
            let trimmed = query.trim();
            if !trimmed.is_empty() {
                let mut list = self.user_queries.entry(uid).or_default();
                list.retain(|q| q != trimmed);
                list.insert(0, trimmed.to_string());
                list.truncate(10);
            }
        }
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

#[async_trait]
impl StorageRepository for MemoryStorage {
    async fn upsert_peer(&self, peer: &TgPeer) -> Result<()> {
        let mut next = peer.clone();
        if let Some(existing) = self.peers.get(&peer.id) {
            // Like the SQL upsert: moderation state and crawl progress survive a recrawl.
            next.status = existing.status.clone();
            next.tgcred_score = existing.tgcred_score;
            next.quality_score = existing.quality_score;
            next.impersonation_risk = existing.impersonation_risk;
            next.last_crawled_msg_id = next.last_crawled_msg_id.max(existing.last_crawled_msg_id);
        }
        // 与 PG `ON CONFLICT (id) DO UPDATE SET tier = EXCLUDED.tier` 对齐：tier 无条件覆盖。
        // 评级粘滞由调用方（engine::ingest_peer）在写入前从既有记录复制，不在本函数里做继承。
        self.peers.insert(peer.id, next);
        Ok(())
    }

    async fn get_peer(&self, peer_id: i64) -> Result<Option<TgPeer>> {
        Ok(self.peers.get(&peer_id).map(|v| v.clone()))
    }

    async fn get_peers_batch(&self, peer_ids: &[i64]) -> Result<HashMap<i64, TgPeer>> {
        let mut out = HashMap::with_capacity(peer_ids.len());
        for id in peer_ids {
            if let Some(p) = self.peers.get(id) {
                out.insert(*id, p.clone());
            }
        }
        Ok(out)
    }

    async fn peer_hot_categories(&self, peer_ids: &[i64]) -> Result<HashMap<i64, Option<i64>>> {
        let mut out = HashMap::with_capacity(peer_ids.len());
        for id in peer_ids {
            if let Some(v) = self.peer_hot_categories.get(id) {
                out.insert(*id, *v);
            }
        }
        Ok(out)
    }

    async fn list_all_peers(&self) -> Result<Vec<TgPeer>> {
        Ok(self
            .peers
            .iter()
            .filter(|e| e.status == PEER_STATUS_INDEXED)
            .map(|e| e.value().clone())
            .collect())
    }

    async fn update_peer_scores(&self, updates: &[(i64, f64, bool)]) -> Result<()> {
        for (peer_id, cred, scam_risk) in updates {
            if let Some(mut p) = self.peers.get_mut(peer_id) {
                p.tgcred_score = *cred;
                p.impersonation_risk = *scam_risk;
                p.updated_at = Utc::now();
            }
        }
        Ok(())
    }

    async fn record_graph_edge(&self, edge: &GraphEdge) -> Result<()> {
        let mut g = self.edges.write();
        let entry = g
            .entry((edge.src_peer_id, edge.dst_peer_id, edge.edge_kind))
            .or_insert(0.0);
        *entry = (*entry + edge.weight).min(10.0);
        Ok(())
    }

    async fn list_graph_edges(&self) -> Result<Vec<GraphEdge>> {
        let g = self.edges.read();
        Ok(g.iter()
            .map(|((src, dst, kind), w)| GraphEdge {
                src_peer_id: *src,
                dst_peer_id: *dst,
                edge_kind: *kind,
                weight: *w,
            })
            .collect())
    }

    async fn upsert_document(&self, doc: &IndexedDocument) -> Result<()> {
        let mut d = doc.clone();
        if d.status.trim().is_empty() {
            d.status = PEER_STATUS_INDEXED.to_string();
        }
        // 与 PG 的 `ON CONFLICT (doc_id) DO UPDATE` 对齐（见 pg_redis.rs upsert_document）：
        //   tier      = CASE WHEN old.tier='F' THEN 'F' ELSE new END   ← 'F' 粘滞
        //   views     = GREATEST(old, new)
        //   forwards  = GREATEST(old, new)
        //   replies / reactions / impressions / clicks 在 DO UPDATE 的 SET 清单里没有，故保留旧值
        // 其余在 SET 清单里的列（title/body/media_codes/media_meta/entity_keys/
        // profile_version/media_fingerprint/is_nsfw/has_vector/simhash/status/
        // gate_reason/indexed_at）按新值覆盖。
        if let Some(mut existing) = self.docs.get_mut(&doc.doc_id) {
            // 旧 tier 仅在等于 'F' 时覆盖新值；否则用新 doc 的 tier（empty 也照收）。
            if existing.tier == "F" {
                d.tier = "F".to_string();
            }
            d.views = existing.views.max(d.views);
            d.forwards = existing.forwards.max(d.forwards);
            d.replies = existing.replies;
            d.reactions = existing.reactions;
            d.impressions = existing.impressions;
            d.clicks = existing.clicks;
            *existing = d;
            return Ok(());
        }
        self.docs.insert(doc.doc_id.clone(), d);
        Ok(())
    }

    async fn get_document(&self, doc_id: &str) -> Result<Option<IndexedDocument>> {
        Ok(self.docs.get(doc_id).map(|d| d.clone()))
    }

    async fn list_peer_top_documents(&self, peer_id: i64, limit: usize) -> Result<Vec<IndexedDocument>> {
        let mut items: Vec<IndexedDocument> = self
            .docs
            .iter()
            .filter(|e| e.value().peer_id == peer_id && e.value().doc_kind != DocKind::Channel && e.value().doc_kind != DocKind::Group)
            .map(|e| e.value().clone())
            .collect();
        items.sort_by(|a, b| b.views.cmp(&a.views).then_with(|| b.published_at.cmp(&a.published_at)));
        items.truncate(limit);
        Ok(items)
    }

    async fn record_click(&self, doc_id: &str, tg_user_id: Option<i64>, kind: DocKind) -> Result<()> {
        let mut adult = None;
        if let Some(mut d) = self.docs.get_mut(doc_id) {
            d.clicks += 1;
            adult = Some(d.is_nsfw || self.peers.get(&d.peer_id).is_some_and(|p| p.is_nsfw));
        }
        if let Some(uid) = tg_user_id {
            {
                let mut prefs = self.user_clicks.entry(uid).or_default();
                *prefs.entry(kind).or_insert(0) += 1;
            }
            if let Some(adult) = adult {
                self.record_adult_signal(uid, adult, if adult { 2 } else { 1 }).await?;
            }
        }
        Ok(())
    }

    async fn record_adult_signal(&self, tg_user_id: i64, adult: bool, weight: u32) -> Result<()> {
        let mut e = self.user_adult.entry(tg_user_id).or_insert((0, 0));
        if adult {
            e.0 += weight as u64;
        } else {
            e.1 += weight as u64;
        }
        if e.0 + e.1 > 200 {
            *e = (e.0 / 2, e.1 / 2);
        }
        Ok(())
    }

    async fn get_adult_affinity(&self, tg_user_id: i64) -> Result<f64> {
        let (a, c) = self.user_adult.get(&tg_user_id).map(|e| *e).unwrap_or((0, 0));
        Ok((a as f64 + 1.0) / ((a + c) as f64 + 2.0))
    }

    async fn record_impressions(&self, doc_ids: &[String]) -> Result<()> {
        for id in doc_ids {
            if let Some(mut d) = self.docs.get_mut(id) {
                d.impressions += 1;
            }
        }
        Ok(())
    }

    async fn set_document_reactions(&self, doc_id: &str, total: i32) -> Result<bool> {
        match self.docs.get_mut(doc_id) {
            Some(mut d) => {
                d.reactions = total.max(0);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn add_document_reactions(&self, doc_id: &str, delta: i32) -> Result<bool> {
        match self.docs.get_mut(doc_id) {
            Some(mut d) => {
                d.reactions = (d.reactions + delta).max(0);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    async fn get_user_category_affinity(&self, tg_user_id: i64) -> Result<HashMap<DocKind, f64>> {
        let Some(counts) = self.user_clicks.get(&tg_user_id) else {
            return Ok(HashMap::new());
        };
        let total: u64 = counts.values().sum();
        if total == 0 {
            return Ok(HashMap::new());
        }
        Ok(counts
            .iter()
            .map(|(k, v)| (*k, *v as f64 / total as f64))
            .collect())
    }

    async fn enqueue_crawl_task(&self, task: CrawlTask) -> Result<bool> {
        let key = crawl_target_key(&task.target);
        let mut q = self.crawl_queue.write();
        if let Some(row) = q.iter_mut().find(|r| crawl_target_key(&r.task.target) == key) {
            // 排队中/处理中不重复入队；已结束（indexed/failed/rejected）的目标可重新入队，
            // 例如人工通过后把浅采任务升级为 full 全量采集。
            if row.state == "queued" || row.state == "processing" {
                return Ok(false);
            }
            row.task = task;
            row.state = "queued".to_string();
            row.owner_node = None;
            row.lease_until = None;
            row.attempts = 0;
            self.seen_targets.insert(key, true);
            return Ok(true);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        q.push(CrawlQueueRow {
            id,
            task,
            state: "queued".to_string(),
            owner_node: None,
            lease_until: None,
            attempts: 0,
        });
        q.sort_by(|a, b| b.task.priority.cmp(&a.task.priority).then(a.id.cmp(&b.id)));
        self.seen_targets.insert(key, true);
        Ok(true)
    }

    async fn get_crawl_checkpoint(&self, subject_key: &str) -> Result<Option<CrawlCheckpoint>> {
        Ok(self.crawl_checkpoints.get(subject_key).map(|c| c.clone()))
    }

    async fn upsert_crawl_checkpoint(&self, checkpoint: &CrawlCheckpoint, lease: Option<&TaskLease>) -> Result<bool> {
        if let Some(lease) = lease {
            if !self.crawl_lease_valid(lease) {
                return Ok(false);
            }
        }
        let mut cp = checkpoint.clone();
        cp.updated_at = Some(Utc::now());
        cp.pending_gaps = merge_crawl_gaps(&cp.pending_gaps, std::iter::empty());
        self.crawl_checkpoints.insert(cp.subject_key.clone(), cp);
        Ok(true)
    }

    async fn append_crawl_sync_change(&self, change: &CrawlSyncChange) -> Result<CrawlSyncChange> {
        let mut rows = self.crawl_sync_changes.write();
        if let Some(existing) = rows.iter().find(|c| c.dedupe_key == change.dedupe_key) {
            return Ok(existing.clone());
        }
        let mut saved = change.clone();
        saved.id = self.next_crawl_sync_change_id.fetch_add(1, Ordering::Relaxed);
        saved.created_at = Some(Utc::now());
        saved.applied_at = None;
        rows.push(saved.clone());
        Ok(saved)
    }

    async fn list_pending_crawl_sync_changes(&self, subject_key: &str, limit: usize) -> Result<Vec<CrawlSyncChange>> {
        let mut out: Vec<CrawlSyncChange> = self
            .crawl_sync_changes
            .read()
            .iter()
            .filter(|c| c.subject_key == subject_key && c.applied_at.is_none())
            .cloned()
            .collect();
        out.sort_by_key(|c| c.id);
        out.truncate(limit);
        Ok(out)
    }

    async fn list_crawl_sync_deletions(&self, subject_key: &str) -> Result<Vec<CrawlSyncChange>> {
        let mut out: Vec<CrawlSyncChange> = self
            .crawl_sync_changes
            .read()
            .iter()
            .filter(|c| c.subject_key == subject_key && c.kind == CrawlSyncChangeKind::Delete)
            .cloned()
            .collect();
        out.sort_by_key(|c| c.id);
        Ok(out)
    }

    async fn mark_crawl_sync_changes_applied(&self, subject_key: &str, ids: &[i64]) -> Result<usize> {
        if ids.is_empty() {
            return Ok(0);
        }
        let now = Utc::now();
        let mut rows = self.crawl_sync_changes.write();
        let mut marked = 0usize;
        for row in rows.iter_mut() {
            if row.subject_key == subject_key && ids.contains(&row.id) && row.applied_at.is_none() {
                row.applied_at = Some(now);
                marked += 1;
            }
        }
        Ok(marked)
    }

    async fn purge_crawl_sync_changes(&self, older_than_days: i64) -> Result<usize> {
        let cutoff = Utc::now() - chrono::Duration::days(older_than_days.max(0));
        let mut rows = self.crawl_sync_changes.write();
        let before = rows.len();
        rows.retain(|c| {
            let Some(created) = c.created_at else { return true };
            if created >= cutoff {
                return true; // 未过期，保留
            }
            // 过期后只删「已应用」的：未应用变更若被删掉就会丢失事件。
            c.applied_at.is_none()
        });
        Ok(before - rows.len())
    }


    async fn acquire_publish_lock(
        &self,
        lock_key: &str,
        owner: &str,
        ttl_secs: i64,
    ) -> Result<Option<PublishLock>> {
        let now = Utc::now();
        let mut locks = self.publish_locks.lock();
        if let Some(existing) = locks.get(lock_key) {
            if existing.expires_at > now && existing.owner != owner {
                return Ok(None);
            }
        }
        let acquired_at = locks
            .get(lock_key)
            .filter(|l| l.owner == owner && l.expires_at > now)
            .map(|l| l.acquired_at)
            .unwrap_or(now);
        let fence = self.publish_fence.fetch_add(1, Ordering::Relaxed);
        let lock = PublishLock {
            lock_key: lock_key.to_string(),
            owner: owner.to_string(),
            fence,
            acquired_at,
            expires_at: now + chrono::Duration::seconds(ttl_secs.clamp(1, 86_400)),
        };
        locks.insert(lock_key.to_string(), lock.clone());
        Ok(Some(lock))
    }

    async fn release_publish_lock(&self, lock_key: &str, owner: &str) -> Result<bool> {
        let mut locks = self.publish_locks.lock();
        if locks.get(lock_key).is_some_and(|l| l.owner == owner) {
            locks.remove(lock_key);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    async fn get_publish_lock(&self, lock_key: &str) -> Result<Option<PublishLock>> {
        let now = Utc::now();
        let locks = self.publish_locks.lock();
        Ok(locks
            .get(lock_key)
            .filter(|l| l.expires_at > now)
            .cloned())
    }

    async fn begin_publish(&self, run: &PublishRunSummary) -> Result<()> {
        self.ingest_metrics.lock().record_begin(run);
        Ok(())
    }

    async fn finalize_publish(
        &self,
        run: &PublishRunSummary,
        checkpoint: Option<&CrawlCheckpoint>,
        samples_ms: &[u64],
        lease: Option<&TaskLease>,
    ) -> Result<IngestMetrics> {
        if let Some(lease) = lease {
            if !self.crawl_lease_valid(lease) {
                return Err(SousouError::Crawler(
                    "crawl task lease lost; publish checkpoint rejected".into(),
                ));
            }
        }
        if let Some(cp) = checkpoint {
            let mut cp = cp.clone();
            cp.updated_at = Some(Utc::now());
            cp.pending_gaps = merge_crawl_gaps(&cp.pending_gaps, std::iter::empty());
            self.crawl_checkpoints.insert(cp.subject_key.clone(), cp);
        }
        let mut metrics = self.ingest_metrics.lock();
        metrics.record_finalize(run, samples_ms);
        Ok(metrics.clone())
    }

    async fn fail_publish(&self, publish_id: &str, error: &str) -> Result<IngestMetrics> {
        let mut metrics = self.ingest_metrics.lock();
        metrics.record_failure(publish_id, error);
        Ok(metrics.clone())
    }

    async fn finish_crawl_task(&self, task: &CrawlTask, state: &str, _reason: Option<&str>) -> Result<()> {
        let key = crawl_target_key(&task.target);
        let mut q = self.crawl_queue.write();
        match q.iter_mut().find(|x| crawl_target_key(&x.task.target) == key) {
            Some(row) => {
                row.task = task.clone();
                row.state = state.to_string();
                row.owner_node = None;
                row.lease_until = None;
            }
            None => {
                let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                q.push(CrawlQueueRow {
                    id,
                    task: task.clone(),
                    state: state.to_string(),
                    owner_node: None,
                    lease_until: None,
                    attempts: 0,
                });
            }
        }
        self.seen_targets.insert(key.clone(), true);
        self.crawl_finished_at.insert(key, Utc::now());
        Ok(())
    }

    async fn requeue_stale_crawls(&self, older_than_hours: i64, limit: usize) -> Result<usize> {
        let now = Utc::now();
        let cutoff = now - Duration::hours(older_than_hours.max(0));
        let mut q = self.crawl_queue.write();
        let mut n = 0;
        for row in q.iter_mut() {
            if n >= limit || !row.task.target.starts_with('@') {
                continue;
            }
            let at = self
                .crawl_finished_at
                .get(&crawl_target_key(&row.task.target))
                .map(|t| *t)
                .unwrap_or(now);
            let due = match row.state.as_str() {
                // 刷新抓取只向前增量；失败的 full 任务保持 full 重试。
                "indexed" | "failed" => at < cutoff || (older_than_hours == 0 && at <= now),
                "processing" => row.lease_until.is_some_and(|t| t < now) || at < now - Duration::hours(1),
                _ => false,
            };
            if due {
                if row.state == "indexed" {
                    row.task.stage = "shallow".to_string();
                }
                row.state = "queued".to_string();
                row.owner_node = None;
                row.lease_until = None;
                n += 1;
            }
        }
        q.sort_by(|a, b| b.task.priority.cmp(&a.task.priority).then(a.id.cmp(&b.id)));
        Ok(n)
    }

    async fn list_submissions(&self, limit: usize) -> Result<Vec<(i64, CrawlTask, String)>> {
        let q = self.crawl_queue.read();
        Ok(q.iter().take(limit).map(|r| (r.id, r.task.clone(), r.state.clone())).collect())
    }

    async fn list_crawler_accounts(&self) -> Result<Vec<CrawlerAccount>> {
        Ok(self.accounts.iter().map(|a| a.value().clone()).collect())
    }

    async fn upsert_crawler_account(&self, account: &CrawlerAccount) -> Result<()> {
        self.accounts.insert(account.id.clone(), account.clone());
        Ok(())
    }

    async fn list_rate_limit_budgets(&self) -> Result<Vec<RateLimitBudget>> {
        Ok(self.rate_limit_budgets.read().values().cloned().collect())
    }

    async fn try_claim_rate_limit_budget(
        &self,
        key: &str,
        owner: &str,
        lease_until: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Option<RateLimitBudget>> {
        let mut map = self.rate_limit_budgets.write();
        let entry = map.entry(key.to_string()).or_insert_with(|| RateLimitBudget {
            key: key.to_string(),
            status: "healthy".to_string(),
            ..Default::default()
        });
        if entry.status.eq_ignore_ascii_case("flood_wait")
            && entry.flood_wait_until.is_none_or(|until| until <= now)
        {
            entry.status = "healthy".to_string();
            entry.flood_wait_until = None;
        }
        if entry.in_flood_wait(now)
            || entry.status.eq_ignore_ascii_case("banned")
            || entry.status.eq_ignore_ascii_case("disabled")
            || !entry.lease_free(now)
        {
            return Ok(None);
        }
        entry.owner = Some(owner.to_string());
        entry.lease_until = Some(lease_until);
        entry.updated_at = Some(now);
        Ok(Some(entry.clone()))
    }

    async fn update_rate_limit_budget_usage(
        &self,
        budget: &RateLimitBudget,
        expected_owner: &str,
    ) -> Result<bool> {
        let mut map = self.rate_limit_budgets.write();
        let Some(row) = map.get_mut(&budget.key) else {
            return Ok(false);
        };
        if row.owner.as_deref() != Some(expected_owner) {
            return Ok(false);
        }
        row.window_day = budget.window_day;
        row.window_count = budget.window_count;
        row.last_used_at = budget.last_used_at;
        row.updated_at = Some(Utc::now());
        Ok(true)
    }

    async fn release_rate_limit_budget(
        &self,
        budget: &RateLimitBudget,
        expected_owner: &str,
    ) -> Result<bool> {
        let mut map = self.rate_limit_budgets.write();
        let Some(row) = map.get_mut(&budget.key) else {
            return Ok(false);
        };
        if row.owner.as_deref() != Some(expected_owner) {
            return Ok(false);
        }
        row.owner = None;
        row.lease_until = None;
        row.status = budget.status.clone();
        row.cooldown_until = budget.cooldown_until;
        row.flood_wait_until = budget.flood_wait_until;
        row.window_day = budget.window_day;
        row.window_count = budget.window_count;
        row.last_used_at = budget.last_used_at;
        row.updated_at = Some(Utc::now());
        Ok(true)
    }

    async fn update_rate_limit_budget_limits(
        &self,
        key: &str,
        status: &str,
        cooldown_until: Option<DateTime<Utc>>,
        flood_wait_until: Option<DateTime<Utc>>,
    ) -> Result<()> {
        let mut map = self.rate_limit_budgets.write();
        let entry = map.entry(key.to_string()).or_insert_with(|| RateLimitBudget {
            key: key.to_string(),
            status: "healthy".to_string(),
            ..Default::default()
        });
        entry.status = status.to_string();
        entry.cooldown_until = cooldown_until;
        entry.flood_wait_until = flood_wait_until;
        entry.updated_at = Some(Utc::now());
        Ok(())
    }

    async fn get_adapter_health(&self, adapter_key: &str) -> Result<Option<AdapterHealth>> {
        Ok(self.adapter_health.read().get(adapter_key).cloned())
    }

    async fn list_adapter_health(&self) -> Result<Vec<AdapterHealth>> {
        let mut out: Vec<AdapterHealth> = self.adapter_health.read().values().cloned().collect();
        out.sort_by(|a, b| a.adapter_key.cmp(&b.adapter_key));
        Ok(out)
    }

    async fn begin_adapter_call(
        &self,
        adapter_key: &str,
        node_id: &str,
        policy: &AdapterHealthPolicy,
        now: DateTime<Utc>,
    ) -> Result<AdapterCallDecision> {
        let mut rows = self.adapter_health.write();
        let health = rows
            .entry(adapter_key.to_string())
            .or_insert_with(|| AdapterHealth::new(adapter_key));
        Ok(adapter_health_on_begin(health, node_id, policy, now))
    }

    async fn finish_adapter_call(
        &self,
        adapter_key: &str,
        node_id: &str,
        success: bool,
        error: Option<&str>,
        policy: &AdapterHealthPolicy,
        now: DateTime<Utc>,
    ) -> Result<AdapterHealth> {
        let mut rows = self.adapter_health.write();
        let health = rows
            .entry(adapter_key.to_string())
            .or_insert_with(|| AdapterHealth::new(adapter_key));
        adapter_health_on_finish(health, node_id, success, error, policy, now);
        Ok(health.clone())
    }

    async fn reset_adapter_health(
        &self,
        adapter_key: &str,
        node_id: &str,
    ) -> Result<AdapterHealth> {
        let mut rows = self.adapter_health.write();
        let health = rows
            .entry(adapter_key.to_string())
            .or_insert_with(|| AdapterHealth::new(adapter_key));
        adapter_health_reset(health, node_id, Utc::now());
        Ok(health.clone())
    }

    async fn find_stale_resident_peers(&self, inactive_days: i64) -> Result<Vec<TgPeer>> {
        let cutoff = Utc::now() - Duration::days(inactive_days);
        Ok(self
            .peers
            .iter()
            .filter(|p| {
                p.resident_account_id.is_some()
                    && p.last_message_at.map(|t| t < cutoff).unwrap_or(true)
            })
            .map(|p| p.value().clone())
            .collect())
    }

    async fn is_peer_blacklisted(&self, peer_id: i64, username: Option<&str>) -> Result<bool> {
        let rules = self.blacklist.read();
        let pid_str = peer_id.to_string();
        let uname = username.unwrap_or_default().to_ascii_lowercase();
        Ok(rules.iter().any(|(_, rtype, pat, _)| match rtype.as_str() {
            "peer_id" => pat == &pid_str,
            "username" => !uname.is_empty() && pat.to_ascii_lowercase() == uname,
            _ => false,
        }))
    }

    async fn add_blacklist_rule(&self, rule_type: &str, pattern: &str, reason: &str) -> Result<()> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let mut rules = self.blacklist.write();
        if !rules.iter().any(|(_, _, p, _)| p == pattern) {
            rules.push((id, rule_type.to_string(), pattern.to_string(), reason.to_string()));
        }
        if rule_type == "peer_id" {
            if let Ok(pid) = pattern.parse::<i64>() {
                if let Some(mut p) = self.peers.get_mut(&pid) {
                    p.status = PEER_STATUS_HIDDEN.to_string();
                }
            }
        } else if rule_type == "username" {
            let uname = pattern.trim_start_matches('@').to_ascii_lowercase();
            for mut p in self.peers.iter_mut() {
                if p.username.as_deref().map(|u| u.to_ascii_lowercase()) == Some(uname.clone()) {
                    p.status = PEER_STATUS_HIDDEN.to_string();
                }
            }
        }
        Ok(())
    }

    async fn list_blacklist_rules(&self) -> Result<Vec<(i64, String, String, String)>> {
        Ok(self.blacklist.read().clone())
    }

    async fn upsert_group_settings(&self, settings: &GroupSettings) -> Result<()> {
        let now = Utc::now();
        let mut s = settings.clone();
        if s.created_at.is_none() {
            let prev = self.groups.get(&s.chat_id).and_then(|g| g.created_at);
            s.created_at = prev.or(Some(now));
        }
        s.updated_at = Some(now);
        self.groups.insert(s.chat_id, s);
        Ok(())
    }

    async fn get_group_settings(&self, chat_id: i64) -> Result<Option<GroupSettings>> {
        Ok(self.groups.get(&chat_id).map(|g| g.clone()))
    }

    async fn list_group_settings(&self) -> Result<Vec<GroupSettings>> {
        let mut out: Vec<GroupSettings> = self.groups.iter().map(|g| g.value().clone()).collect();
        out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(out)
    }

    async fn list_group_settings_by_owner(&self, owner_tg_uid: i64) -> Result<Vec<GroupSettings>> {
        let mut out: Vec<GroupSettings> = self
            .groups
            .iter()
            .filter(|g| g.value().owner_tg_uid == owner_tg_uid)
            .map(|g| g.value().clone())
            .collect();
        out.sort_by(|a, b| a.chat_title.cmp(&b.chat_title));
        Ok(out)
    }

    async fn list_active_ads(&self, include_nsfw: bool) -> Result<Vec<AdCampaign>> {
        Ok(self
            .ads
            .iter()
            .filter(|a| {
                let c = a.value();
                let prepaid = c.prepaid || c.order_id.is_some();
                let owner_can_pay = prepaid
                    || !c.is_wallet_billed()
                    || self
                        .wallets
                        .get(&c.owner_tg_uid)
                        .map(|w| w.ad_balance_cents > 0)
                        .unwrap_or(false);
                c.is_active
                    && c.audit_status == "approved"
                    && (prepaid || self.effective_spent_today(c) < c.daily_budget_cents)
                    && (include_nsfw || !c.is_nsfw)
                    && owner_can_pay
            })
            .map(|a| self.with_effective_spend(a.value()))
            .collect())
    }

    async fn create_ad_campaign(&self, mut ad: AdCampaign) -> Result<i64> {
        let id = if ad.id > 0 {
            // Keep the shared counter ahead of explicit ids so later auto ids never collide.
            self.next_id.fetch_max(ad.id + 1, Ordering::Relaxed);
            ad.id
        } else {
            self.next_id.fetch_add(1, Ordering::Relaxed)
        };
        ad.id = id;
        self.ads.insert(id, ad);
        Ok(id)
    }

    async fn charge_ad_impression(&self, campaign_id: i64) -> Result<()> {
        let _guard = self.money_lock.lock();
        let Some(ad) = self.ads.get(&campaign_id).map(|a| a.clone()) else {
            return Ok(());
        };
        if ad.prepaid || ad.order_id.is_some() {
            if let Some(mut a) = self.ads.get_mut(&campaign_id) {
                a.impressions += 1;
            }
            return Ok(());
        }
        let today = Self::today();
        let (day, remainder) = self.ad_billing.get(&campaign_id).map(|b| *b).unwrap_or((today, 0));
        let acc = remainder as i64 + ad.bid_cpm_cents.max(0) as i64;
        let due_cents = acc / 1000;
        let new_remainder = (acc % 1000) as i32;

        let charged = if ad.is_wallet_billed() && due_cents > 0 {
            let charged = {
                let mut w = self.wallet_mut(ad.owner_tg_uid);
                let charged = due_cents.min(w.ad_balance_cents.max(0));
                w.ad_balance_cents -= charged;
                charged
            };
            if charged > 0 {
                self.bump_ledger(
                    &format!("adspend:{campaign_id}:{today}"),
                    ad.owner_tg_uid,
                    "ad_spend",
                    BalanceKind::Ad,
                    -charged,
                    &format!("campaign #{campaign_id} daily spend"),
                );
            }
            charged
        } else {
            due_cents
        };

        if let Some(mut a) = self.ads.get_mut(&campaign_id) {
            a.impressions += 1;
            a.spent_today_cents = if day == today { a.spent_today_cents + charged as i32 } else { charged as i32 };
            a.total_spent_cents += charged;
        }
        self.ad_billing.insert(campaign_id, (today, new_remainder));
        Ok(())
    }

    async fn record_ad_click(&self, campaign_id: i64) -> Result<Option<String>> {
        if let Some(mut ad) = self.ads.get_mut(&campaign_id) {
            ad.clicks += 1;
            return Ok(Some(ad.target_url.clone()));
        }
        Ok(None)
    }

    async fn list_ad_slots(&self, include_disabled: bool) -> Result<Vec<AdSlot>> {
        let mut slots: Vec<AdSlot> = self
            .ad_slots
            .read()
            .iter()
            .filter(|s| include_disabled || s.enabled)
            .cloned()
            .collect();
        slots.sort_by_key(|s| s.id);
        Ok(slots)
    }

    async fn get_ad_slot(&self, id: i64) -> Result<Option<AdSlot>> {
        Ok(self.ad_slots.read().iter().find(|s| s.id == id).cloned())
    }

    async fn upsert_ad_slot(&self, slot: &AdSlot) -> Result<AdSlot> {
        validate_ad_slot(slot)?;
        let key = slot.slot_key.trim().to_string();
        if key.is_empty() {
            return Err(SousouError::Config("ad_slot: slot_key 不能为空".into()));
        }
        let mut rows = self.ad_slots.write();
        if slot.id > 0 {
            if rows.iter().any(|s| s.id != slot.id && s.slot_key == key) {
                return Err(SousouError::Config("ad_slot: slot_key 已存在".into()));
            }
            let Some(existing) = rows.iter_mut().find(|s| s.id == slot.id) else {
                return Err(SousouError::NotFound(format!("ad slot #{}", slot.id)));
            };
            *existing = AdSlot {
                id: slot.id,
                slot_key: key,
                name: slot.name.trim().to_string(),
                kind: slot.kind.trim().to_string(),
                description: slot.description.trim().to_string(),
                price_cents: slot.price_cents,
                duration_days: slot.duration_days,
                capacity: slot.capacity,
                target_chat: slot.target_chat.trim().to_string(),
                revenue_share_bps: slot.revenue_share_bps,
                rank_prices_cents: slot.rank_prices_cents.clone(),
                enabled: slot.enabled,
            };
            Ok(existing.clone())
        } else {
            if rows.iter().any(|s| s.slot_key == key) {
                return Err(SousouError::Config("ad_slot: slot_key 已存在".into()));
            }
            let id = rows.iter().map(|s| s.id).max().unwrap_or(0) + 1;
            let created = AdSlot {
                id,
                slot_key: key,
                name: slot.name.trim().to_string(),
                kind: slot.kind.trim().to_string(),
                description: slot.description.trim().to_string(),
                price_cents: slot.price_cents,
                duration_days: slot.duration_days,
                capacity: slot.capacity,
                target_chat: slot.target_chat.trim().to_string(),
                revenue_share_bps: slot.revenue_share_bps,
                rank_prices_cents: slot.rank_prices_cents.clone(),
                enabled: slot.enabled,
            };
            rows.push(created.clone());
            Ok(created)
        }
    }

    async fn delete_ad_slot(&self, id: i64) -> Result<bool> {
        if self.ad_orders.read().iter().any(|o| o.slot_id == id) {
            return Ok(false);
        }
        let mut rows = self.ad_slots.write();
        let before = rows.len();
        rows.retain(|s| s.id != id);
        Ok(rows.len() != before)
    }

    async fn create_ad_order(&self, owner_tg_uid: i64, draft: &AdOrderDraft) -> Result<AdOrder> {
        if owner_tg_uid <= 0 {
            return Err(SousouError::Config("ad_order: 用户无效".into()));
        }
        let _guard = self.money_lock.lock();
        let slot = self
            .ad_slots
            .read()
            .iter()
            .find(|s| s.id == draft.slot_id)
            .cloned()
            .ok_or_else(|| SousouError::NotFound(format!("ad slot #{}", draft.slot_id)))?;
        let request_key = draft.request_key.trim().to_string();
        if !request_key.is_empty() {
            if let Some(existing) = self
                .ad_orders
                .read()
                .iter()
                .find(|o| o.owner_tg_uid == owner_tg_uid && o.request_key == request_key)
            {
                return Ok(existing.clone());
            }
        }
        if !slot.enabled {
            return Err(SousouError::Config("广告位暂未开放购买".into()));
        }
        validate_ad_order_draft(&slot, draft)?;
        let keyword = normalize_keyword(&draft.keyword);
        let target_chat = if !ad_kind_is_external(&slot.kind) {
            String::new()
        } else if draft.target_chat.trim().is_empty() {
            slot.target_chat.trim().to_string()
        } else {
            draft.target_chat.trim().to_string()
        };
        let now = Utc::now();
        let is_keyword_rank = slot.kind == AD_KIND_KEYWORD_RANK;
        let rank_position = if is_keyword_rank { draft.rank_position } else { None };
        let unit_price = if let Some(rank) = rank_position {
            draft
                .quoted_price_cents
                .or_else(|| keyword_rank_price_cents(&slot, rank))
                .ok_or_else(|| SousouError::Config("ad_order: 关键词排名价格未配置".into()))?
        } else {
            slot.price_cents
        };
        if is_keyword_rank {
            let rank = rank_position.unwrap_or(0);
            let occupied = self.ad_orders.read().iter().any(|o| {
                o.kind == AD_KIND_KEYWORD_RANK
                    && o.keyword.eq_ignore_ascii_case(&keyword)
                    && o.rank_position == Some(rank)
                    && (o.status == AD_ORDER_PENDING_REVIEW
                        || (o.status == AD_ORDER_ACTIVE && o.ends_at.is_some_and(|e| e > now)))
            });
            if occupied {
                return Err(SousouError::Config(
                    "该名次已售，请选择其他名次或订阅到期提醒".into(),
                ));
            }
        } else {
            let scoped = ad_capacity_scoped_by_keyword(&slot.kind, &keyword);
            let live_count = self
                .ad_orders
                .read()
                .iter()
                .filter(|o| {
                    o.slot_id == slot.id
                        && (!scoped || o.keyword.eq_ignore_ascii_case(&keyword))
                        && (matches!(
                            o.status.as_str(),
                            AD_ORDER_PENDING_REVIEW | AD_ORDER_DISPATCHING | AD_ORDER_DELIVERY_ISSUE
                        ) || (o.status == AD_ORDER_ACTIVE && o.ends_at.is_some_and(|e| e > now)))
                })
                .count();
            if live_count >= slot.capacity as usize {
                return Err(SousouError::Config("该广告位名额已满，请稍后购买".into()));
            }
        }
        let id = self.ad_orders.read().iter().map(|o| o.id).max().unwrap_or(0) + 1;
        // 创建订单只快照价格与规则，不扣款、不占名额；支付在 pay_ad_order 中统一完成。
        let pending_status = if unit_price > 0 {
            AD_ORDER_PENDING_PAYMENT
        } else {
            AD_ORDER_PENDING_REVIEW
        };
        let quote_expires_at = if is_keyword_rank {
            Some(now + Duration::hours(AD_KEYWORD_QUOTE_TTL_HOURS))
        } else {
            None
        };
        let order = AdOrder {
            id,
            owner_tg_uid,
            slot_id: slot.id,
            request_key,
            slot_name: slot.name.clone(),
            kind: slot.kind.clone(),
            price_cents: unit_price,
            duration_days: slot.duration_days,
            target_chat,
            rank_position,
            quote_expires_at,
            quote_snapshot: draft
                .quote_snapshot
                .clone()
                .unwrap_or_else(|| serde_json::json!({})),
            title: draft.title.trim().to_string(),
            target_url: draft.target_url.trim().to_string(),
            keyword,
            content: draft.content.trim().to_string(),
            match_mode: if draft.match_mode.trim().is_empty() {
                "broad".to_string()
            } else {
                draft.match_mode.trim().to_string()
            },
            is_nsfw: draft.is_nsfw,
            revenue_share_bps: slot.revenue_share_bps,
            status: pending_status.to_string(),
            review_note: String::new(),
            reviewed_at: None,
            starts_at: None,
            ends_at: None,
            delivered_at: None,
            delivery_message_id: None,
            delivery_error: String::new(),
            refunded_at: None,
            created_at: Some(now),
            updated_at: Some(now),
        };
        self.ad_orders.write().push(order.clone());
        Ok(order)
    }

    async fn pay_ad_order(&self, id: i64, owner_tg_uid: i64) -> Result<AdOrder> {
        let _guard = self.money_lock.lock();
        let Some(mut order) = self.ad_orders.read().iter().find(|o| o.id == id).cloned() else {
            return Err(SousouError::NotFound(format!("ad order #{id}")));
        };
        if order.owner_tg_uid != owner_tg_uid {
            return Err(SousouError::NotFound(format!("ad order #{id}")));
        }
        // 幂等：已支付或已终结的订单重复点击直接返回原状态，不重复扣款。
        if order.status != AD_ORDER_PENDING_PAYMENT {
            return Ok(order);
        }
        let slot = self
            .ad_slots
            .read()
            .iter()
            .find(|s| s.id == order.slot_id)
            .cloned()
            .ok_or_else(|| SousouError::NotFound(format!("ad slot #{}", order.slot_id)))?;
        if !slot.enabled {
            return Err(SousouError::Config("广告位暂未开放购买".into()));
        }
        let now = Utc::now();
        if order.kind == AD_KIND_KEYWORD_RANK {
            let rank = order.rank_position.unwrap_or(0);
            let occupied = self.ad_orders.read().iter().any(|o| {
                o.id != order.id
                    && o.kind == AD_KIND_KEYWORD_RANK
                    && o.keyword.eq_ignore_ascii_case(&order.keyword)
                    && o.rank_position == Some(rank)
                    && (o.status == AD_ORDER_PENDING_REVIEW
                        || (o.status == AD_ORDER_ACTIVE && o.ends_at.is_some_and(|e| e > now)))
            });
            if occupied {
                return Err(SousouError::Config(
                    "该名次已售，请选择其他名次或订阅到期提醒".into(),
                ));
            }
        } else {
            let scoped = ad_capacity_scoped_by_keyword(&slot.kind, &order.keyword);
            let live_count = self
                .ad_orders
                .read()
                .iter()
                .filter(|o| {
                    o.id != order.id
                        && o.slot_id == slot.id
                        && (!scoped || o.keyword.eq_ignore_ascii_case(&order.keyword))
                        && (matches!(
                            o.status.as_str(),
                            AD_ORDER_PENDING_REVIEW | AD_ORDER_DISPATCHING | AD_ORDER_DELIVERY_ISSUE
                        ) || (o.status == AD_ORDER_ACTIVE && o.ends_at.is_some_and(|e| e > now)))
                })
                .count();
            if live_count >= slot.capacity as usize {
                return Err(SousouError::Config("该广告位名额已满，请稍后购买".into()));
            }
        }
        if order.price_cents > 0 {
            let available = self
                .wallets
                .get(&owner_tg_uid)
                .map(|w| w.ad_balance_cents)
                .unwrap_or(0);
            if available < order.price_cents {
                return Err(SousouError::InsufficientBalance {
                    required: order.price_cents,
                    available,
                });
            }
            self.wallet_mut(owner_tg_uid).ad_balance_cents -= order.price_cents;
            let memo = format!("购买广告位 {} #{}", order.slot_name, order.id);
            if !self.push_ledger(
                &format!("adorder:{}:pay", order.id),
                owner_tg_uid,
                "ad_purchase",
                BalanceKind::Ad,
                -order.price_cents,
                &memo,
            ) {
                self.wallet_mut(owner_tg_uid).ad_balance_cents += order.price_cents;
                return Err(SousouError::Internal("重复的广告订单支付键".into()));
            }
        }
        order.status = AD_ORDER_PENDING_REVIEW.to_string();
        order.updated_at = Some(now);
        if let Some(row) = self.ad_orders.write().iter_mut().find(|o| o.id == id) {
            *row = order.clone();
        }
        Ok(order)
    }

    async fn get_ad_order(&self, id: i64) -> Result<Option<AdOrder>> {
        Ok(self.ad_orders.read().iter().find(|o| o.id == id).cloned())
    }

    async fn update_ad_order_creative(
        &self,
        id: i64,
        owner_tg_uid: i64,
        title: &str,
        target_url: &str,
        content: &str,
    ) -> Result<Option<AdOrder>> {
        validate_ad_order_creative(title, target_url, content)?;
        let mut rows = self.ad_orders.write();
        let Some(order) = rows.iter_mut().find(|o| o.id == id) else {
            return Ok(None);
        };
        if order.owner_tg_uid != owner_tg_uid {
            return Ok(None);
        }
        if !matches!(order.status.as_str(), AD_ORDER_PENDING_PAYMENT | AD_ORDER_PENDING_REVIEW) {
            return Err(SousouError::Config(
                "订单已进入投放或终结，不能修改创意".into(),
            ));
        }
        order.title = title.trim().to_string();
        order.target_url = target_url.trim().to_string();
        order.content = content.trim().to_string();
        order.updated_at = Some(Utc::now());
        let updated = order.clone();
        drop(rows);
        Ok(Some(updated))
    }

    async fn list_ad_orders(
        &self,
        status: Option<&str>,
        owner_tg_uid: Option<i64>,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let status = status.map(str::trim).filter(|s| !s.is_empty());
        let mut rows: Vec<AdOrder> = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| status.is_none_or(|s| o.status == s))
            .filter(|o| owner_tg_uid.is_none_or(|u| o.owner_tg_uid == u))
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit.clamp(1, 1000));
        Ok(rows)
    }

    async fn list_ad_orders_for_keyword(
        &self,
        kind: &str,
        keyword: &str,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let needle = normalize_keyword(keyword);
        let mut rows: Vec<AdOrder> = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| o.kind == kind && normalize_keyword(&o.keyword) == needle)
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit.clamp(1, 1000));
        Ok(rows)
    }

    async fn list_active_keyword_rank_orders(
        &self,
        keyword: &str,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let needle = normalize_keyword(keyword);
        if needle.is_empty() {
            return Ok(Vec::new());
        }
        let mut rows: Vec<AdOrder> = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| {
                o.kind == AD_KIND_KEYWORD_RANK
                    && normalize_keyword(&o.keyword) == needle
                    && o.status == AD_ORDER_ACTIVE
                    && o.starts_at.is_none_or(|s| s <= now)
                    && o.ends_at.is_some_and(|e| e > now)
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            a.rank_position
                .unwrap_or(i32::MAX)
                .cmp(&b.rank_position.unwrap_or(i32::MAX))
                .then(a.id.cmp(&b.id))
        });
        rows.truncate(limit.clamp(1, 1000));
        Ok(rows)
    }

    async fn list_active_keyword_rank_candidates(
        &self,
        query: &str,
        now: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<AdOrder>> {
        let query_norm = normalize_keyword(query);
        if query_norm.is_empty() {
            return Ok(Vec::new());
        }
        let mut rows: Vec<AdOrder> = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| {
                let kw = normalize_keyword(&o.keyword);
                o.kind == AD_KIND_KEYWORD_RANK
                    && o.status == AD_ORDER_ACTIVE
                    && o.starts_at.is_none_or(|s| s <= now)
                    && o.ends_at.is_some_and(|e| e > now)
                    && !kw.is_empty()
                    && (kw == query_norm || query_norm.contains(&kw))
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            let ka = normalize_keyword(&a.keyword);
            let kb = normalize_keyword(&b.keyword);
            (kb == query_norm)
                .cmp(&(ka == query_norm))
                .then(kb.chars().count().cmp(&ka.chars().count()))
                .then(
                    a.rank_position
                        .unwrap_or(i32::MAX)
                        .cmp(&b.rank_position.unwrap_or(i32::MAX)),
                )
                .then(a.id.cmp(&b.id))
        });
        rows.truncate(limit.clamp(1, 1000));
        Ok(rows)
    }

    async fn keyword_traffic_snapshot(
        &self,
        keyword: &str,
        capacity: i32,
        now: DateTime<Utc>,
    ) -> Result<KeywordTrafficSnapshot> {
        let keyword_norm = normalize_keyword(keyword);
        if keyword_norm.is_empty() {
            return Ok(KeywordTrafficSnapshot::empty(keyword_norm, capacity, now));
        }
        let (y0, y1) = HotWindow::Yesterday.range(now);
        let (d0, d1) = (y0 - Duration::days(1), y0);
        let (w0, w1) = HotWindow::SevenDays.range(now);
        let (pw0, pw1) = pricing_week_window(now);
        let since_30d = now - Duration::days(30);

        let logs = self.search_logs.read();
        let mut yesterday_searches = 0i64;
        let mut day_before_searches = 0i64;
        let mut seven_day_searches = 0i64;
        let mut searchers = HashSet::new();
        let mut pricing_week_searches = 0i64;
        let mut pricing_searchers = HashSet::new();
        for log in logs.iter() {
            if log.query_norm != keyword_norm {
                continue;
            }
            if log.at >= y0 && log.at < y1 {
                yesterday_searches += 1;
            }
            if log.at >= d0 && log.at < d1 {
                day_before_searches += 1;
            }
            if log.at >= w0 && log.at < w1 {
                seven_day_searches += 1;
                if let Some(uid) = log.tg_user_id {
                    searchers.insert(uid);
                }
            }
            if log.at >= pw0 && log.at < pw1 {
                pricing_week_searches += 1;
                if let Some(uid) = log.tg_user_id {
                    pricing_searchers.insert(uid);
                }
            }
        }

        let mut ad_impressions_yesterday = 0i64;
        let mut ad_clicks_yesterday = 0i64;
        let mut related_impressions_yesterday = 0i64;
        let mut related_impressions_day_before = 0i64;
        for event in self.traffic_events.read().iter() {
            if event.placement.trim().is_empty() || event.matched_keyword_norm != keyword_norm {
                continue;
            }
            let at = event.occurred_at.unwrap_or_else(Utc::now);
            let in_yesterday = at >= y0 && at < y1;
            let in_day_before = at >= d0 && at < d1;
            if in_yesterday {
                match event.event_type.as_str() {
                    TRAFFIC_EVENT_IMPRESSION => ad_impressions_yesterday += 1,
                    TRAFFIC_EVENT_AD_CLICK => ad_clicks_yesterday += 1,
                    _ => {}
                }
            }
            if event.event_type == TRAFFIC_EVENT_IMPRESSION
                && !event.query_norm.is_empty()
                && event.query_norm != event.matched_keyword_norm
            {
                if in_yesterday {
                    related_impressions_yesterday += 1;
                } else if in_day_before {
                    related_impressions_day_before += 1;
                }
            }
        }

        let orders = self.ad_orders.read();
        let mut occupied: HashSet<i32> = HashSet::new();
        let mut paid_orders_30d = 0i64;
        let mut last_paid: Option<(DateTime<Utc>, i64)> = None;
        for order in orders.iter() {
            if order.kind != AD_KIND_KEYWORD_RANK
                || normalize_keyword(&order.keyword) != keyword_norm
            {
                continue;
            }
            let live = order.status == AD_ORDER_PENDING_REVIEW
                || (order.status == AD_ORDER_ACTIVE && order.ends_at.is_some_and(|e| e > now));
            if live {
                if let Some(rank) = order.rank_position {
                    occupied.insert(rank);
                }
            }
            let paid = matches!(
                order.status.as_str(),
                AD_ORDER_PENDING_REVIEW | AD_ORDER_ACTIVE | AD_ORDER_COMPLETED
            );
            if paid {
                if order.created_at.is_some_and(|at| at >= since_30d) {
                    paid_orders_30d += 1;
                }
                let at = order.created_at.unwrap_or(DateTime::<Utc>::MIN_UTC);
                if last_paid.map(|(prev, _)| at > prev).unwrap_or(true) {
                    last_paid = Some((at, order.price_cents));
                }
            }
        }
        let prefix = format!("keyword_rank:{keyword_norm}:");
        let reminder_count = self
            .ad_inventory_reminders
            .iter()
            .filter(|entry| entry.key().1.starts_with(&prefix))
            .count() as i64;

        let occupied_ranks = occupied.len();
        let open_ranks = (capacity.max(0) as usize).saturating_sub(occupied_ranks);
        Ok(KeywordTrafficSnapshot {
            keyword_norm,
            computed_at: now,
            yesterday_searches,
            day_before_searches,
            seven_day_searches,
            seven_day_unique_searchers: searchers.len() as i64,
            pricing_week_start: pw0,
            pricing_week_end: pw1,
            pricing_week_searches,
            pricing_week_unique_searchers: pricing_searchers.len() as i64,
            related_impressions_yesterday,
            related_impressions_day_before,
            occupied_ranks,
            open_ranks,
            reminder_count,
            paid_orders_30d,
            last_paid_price_cents: last_paid.map(|(_, price)| price),
            ad_impressions_yesterday,
            ad_clicks_yesterday,
        })
    }

    async fn record_traffic_events(&self, events: &[TrafficEvent]) -> Result<()> {
        let now = Utc::now();
        let mut touched_tasks: Vec<i64> = Vec::new();
        {
            let mut rows = self.traffic_events.write();
            for event in events {
                if let Some(key) = event
                    .dedupe_key
                    .as_deref()
                    .map(str::trim)
                    .filter(|key| !key.is_empty())
                {
                    if rows.iter().any(|row| row.dedupe_key.as_deref() == Some(key)) {
                        continue;
                    }
                }
                let mut row = event.clone();
                if row.id <= 0 {
                    row.id = self.next_id.fetch_add(1, Ordering::Relaxed);
                }
                if row.occurred_at.is_none() {
                    row.occurred_at = Some(now);
                }
                if row.received_at.is_none() {
                    row.received_at = Some(now);
                }
                if row.attribution_level.trim().is_empty() {
                    row.attribution_level = AttributionLevel::Unknown.as_str().to_string();
                }
                if row.search_task_id.is_some() && row.surface == "search_callback" {
                    if let Some(task_id) = row.search_task_id {
                        touched_tasks.push(task_id);
                    }
                }
                rows.push(row);
            }
        }
        if !touched_tasks.is_empty() {
            let mut tasks = self.search_tasks.write();
            for task_id in touched_tasks {
                if let Some(task) = tasks.iter_mut().find(|t| t.id == task_id) {
                    task.revision += 1;
                    task.interaction_count += 1;
                    task.last_interaction_at = Some(now);
                    task.updated_at = Some(now);
                }
            }
        }
        Ok(())
    }

    async fn list_traffic_events(
        &self,
        task_id: Option<i64>,
        order_id: Option<i64>,
        limit: usize,
    ) -> Result<Vec<TrafficEvent>> {
        let mut rows: Vec<TrafficEvent> = self
            .traffic_events
            .read()
            .iter()
            .filter(|e| task_id.is_none_or(|id| e.search_task_id == Some(id)))
            .filter(|e| order_id.is_none_or(|id| e.order_id == Some(id)))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        rows.truncate(limit.clamp(1, 5000));
        Ok(rows)
    }

    async fn create_traffic_tokens(&self, tokens: &[TrafficToken]) -> Result<()> {
        let mut rows = self.traffic_tokens.write();
        let now = Utc::now();
        for token in tokens {
            let mut row = token.clone();
            if row.created_at.is_none() {
                row.created_at = Some(now);
            }
            rows.insert(row.token.clone(), row);
        }
        Ok(())
    }

    async fn get_traffic_token(&self, token: &str) -> Result<Option<TrafficToken>> {
        Ok(self.traffic_tokens.read().get(token.trim()).cloned())
    }

    async fn consume_traffic_token(&self, token: &str) -> Result<Option<TrafficToken>> {
        let now = Utc::now();
        let mut rows = self.traffic_tokens.write();
        let Some(row) = rows.get_mut(token.trim()) else {
            return Ok(None);
        };
        if !row.is_usable(now) {
            return Ok(None);
        }
        if row.single_use {
            row.used_at = Some(now);
        }
        Ok(Some(row.clone()))
    }

    async fn find_traffic_token_by_target(
        &self,
        purpose: &str,
        target_ref: &str,
    ) -> Result<Option<TrafficToken>> {
        let now = Utc::now();
        Ok(self
            .traffic_tokens
            .read()
            .values()
            .filter(|t| t.purpose == purpose && t.target_ref == target_ref && t.is_usable(now))
            .max_by(|a, b| a.created_at.cmp(&b.created_at))
            .cloned())
    }

    async fn set_ad_inventory_reminder(
        &self,
        owner_tg_uid: i64,
        inventory_key: &str,
        subscribed: bool,
    ) -> Result<()> {
        let key = inventory_key.trim();
        if owner_tg_uid <= 0 || key.is_empty() {
            return Err(SousouError::Config("ad_reminder: 参数无效".into()));
        }
        let map_key = (owner_tg_uid, key.to_string());
        if subscribed {
            self.ad_inventory_reminders.insert(map_key, Utc::now());
        } else {
            self.ad_inventory_reminders.remove(&map_key);
        }
        Ok(())
    }

    async fn list_ad_inventory_reminders(&self, owner_tg_uid: i64) -> Result<Vec<String>> {
        let mut keys: Vec<String> = self
            .ad_inventory_reminders
            .iter()
            .filter(|e| e.key().0 == owner_tg_uid)
            .map(|e| e.key().1.clone())
            .collect();
        keys.sort();
        Ok(keys)
    }

    async fn count_ad_inventory_reminders(&self, inventory_key: &str) -> Result<i64> {
        let key = inventory_key.trim();
        Ok(self
            .ad_inventory_reminders
            .iter()
            .filter(|e| e.key().1 == key)
            .count() as i64)
    }

    async fn review_ad_order(&self, id: i64, approve: bool, note: &str) -> Result<Option<AdOrder>> {
        let _guard = self.money_lock.lock();
        let Some(existing) = self.ad_orders.read().iter().find(|o| o.id == id).cloned() else {
            return Ok(None);
        };
        if existing.status != AD_ORDER_PENDING_REVIEW {
            return Err(SousouError::Config(format!(
                "订单当前状态为 {}，不能审核",
                existing.status
            )));
        }
        if approve && existing.kind == AD_KIND_KEYWORD_RANK && existing.target_url.trim().is_empty() {
            return Err(SousouError::Config(
                "关键词排名订单缺少投放链接，待补全创意后再审核".into(),
            ));
        }
        let now = Utc::now();
        let mut order = existing;
        order.review_note = note.trim().to_string();
        order.reviewed_at = Some(now);
        order.updated_at = Some(now);
        if approve {
            if order.kind == AD_KIND_KEYWORD_RANK {
                // 固定名次库存：直接激活订单，不创建通用竞价影子。
                order.status = AD_ORDER_ACTIVE.to_string();
                order.starts_at = Some(now);
                order.ends_at = Some(now + Duration::days(order.duration_days as i64));
                order.delivered_at = Some(now);
            } else if let Some(placement) = ad_placement_for_kind(&order.kind) {
                let keywords: Vec<String> = if order.keyword.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![order.keyword.trim().to_string()]
                };
                let bid_weight = (order.price_cents / (order.duration_days.max(1) as i64))
                    .clamp(1, i32::MAX as i64) as i32;
                let campaign_id = self.next_id.fetch_add(1, Ordering::Relaxed);
                self.ads.insert(
                    campaign_id,
                    AdCampaign {
                        id: campaign_id,
                        owner_tg_uid: order.owner_tg_uid,
                        advertiser: format!("UID:{}", order.owner_tg_uid),
                        placement: placement.to_string(),
                        keywords,
                        match_mode: order.match_mode.clone(),
                        title: order.title.clone(),
                        target_url: order.target_url.clone(),
                        is_nsfw: order.is_nsfw,
                        bid_cpm_cents: bid_weight,
                        daily_budget_cents: 0,
                        audit_status: "approved".to_string(),
                        is_active: true,
                        prepaid: true,
                        order_id: Some(order.id),
                        ..Default::default()
                    },
                );
                order.status = AD_ORDER_ACTIVE.to_string();
                order.starts_at = Some(now);
                order.ends_at = Some(now + Duration::days(order.duration_days as i64));
                order.delivered_at = Some(now);
            } else {
                order.status = AD_ORDER_DISPATCHING.to_string();
            }
        } else {
            order.status = AD_ORDER_REJECTED.to_string();
            order.refunded_at = Some(now);
            self.refund_ad_order_wallet(&order);
        }
        if let Some(row) = self.ad_orders.write().iter_mut().find(|o| o.id == id) {
            *row = order.clone();
        }
        Ok(Some(order))
    }

    async fn mark_ad_order_delivered(&self, id: i64, message_id: Option<i64>) -> Result<Option<AdOrder>> {
        let _guard = self.money_lock.lock();
        let mut rows = self.ad_orders.write();
        let Some(order) = rows.iter_mut().find(|o| o.id == id) else {
            return Ok(None);
        };
        if !order.is_external()
            || !matches!(order.status.as_str(), AD_ORDER_DISPATCHING | AD_ORDER_DELIVERY_ISSUE)
        {
            return Err(SousouError::Config("只有待投放/投放异常的外部广告订单可以确认投放".into()));
        }
        let now = Utc::now();
        order.status = AD_ORDER_ACTIVE.to_string();
        order.starts_at = Some(now);
        order.ends_at = Some(now + Duration::days(order.duration_days as i64));
        order.delivered_at = Some(now);
        if message_id.is_some() {
            order.delivery_message_id = message_id;
        }
        order.delivery_error.clear();
        order.updated_at = Some(now);
        Ok(Some(order.clone()))
    }

    async fn mark_ad_order_delivery_issue(&self, id: i64, error: &str) -> Result<Option<AdOrder>> {
        let mut rows = self.ad_orders.write();
        let Some(order) = rows.iter_mut().find(|o| o.id == id) else {
            return Ok(None);
        };
        if !order.is_external()
            || !matches!(order.status.as_str(), AD_ORDER_DISPATCHING | AD_ORDER_DELIVERY_ISSUE)
        {
            return Ok(None);
        }
        order.status = AD_ORDER_DELIVERY_ISSUE.to_string();
        order.delivery_error = error.trim().to_string();
        order.updated_at = Some(Utc::now());
        Ok(Some(order.clone()))
    }

    async fn refund_ad_order(&self, id: i64, note: &str) -> Result<Option<AdOrder>> {
        let _guard = self.money_lock.lock();
        let Some(existing) = self.ad_orders.read().iter().find(|o| o.id == id).cloned() else {
            return Ok(None);
        };
        if matches!(existing.status.as_str(), AD_ORDER_REFUNDED | AD_ORDER_REJECTED) {
            return Ok(Some(existing));
        }
        if matches!(existing.status.as_str(), AD_ORDER_ACTIVE | AD_ORDER_COMPLETED) {
            return Err(SousouError::Config("已开始投放的订单不能直接退款".into()));
        }
        if existing.status == AD_ORDER_PENDING_PAYMENT {
            return Err(SousouError::Config("未支付订单不能退款".into()));
        }
        let mut order = existing;
        order.status = AD_ORDER_REFUNDED.to_string();
        order.refunded_at = Some(Utc::now());
        order.updated_at = order.refunded_at;
        if !note.trim().is_empty() {
            order.review_note = note.trim().to_string();
        }
        self.refund_ad_order_wallet(&order);
        if let Some(row) = self.ad_orders.write().iter_mut().find(|o| o.id == id) {
            *row = order.clone();
        }
        Ok(Some(order))
    }

    async fn expire_ad_orders(&self, now: DateTime<Utc>) -> Result<u64> {
        let _guard = self.money_lock.lock();
        let mut expired_ids = Vec::new();
        {
            let mut rows = self.ad_orders.write();
            for order in rows.iter_mut() {
                if order.status == AD_ORDER_ACTIVE && order.ends_at.is_some_and(|e| e <= now) {
                    order.status = AD_ORDER_COMPLETED.to_string();
                    order.updated_at = Some(now);
                    expired_ids.push(order.id);
                }
            }
        }
        if !expired_ids.is_empty() {
            for mut ad in self.ads.iter_mut() {
                if ad.order_id.is_some_and(|oid| expired_ids.contains(&oid)) {
                    ad.is_active = false;
                }
            }
        }
        Ok(expired_ids.len() as u64)
    }

    async fn list_ad_revenue_candidates(&self) -> Result<Vec<AdRevenueCandidate>> {
        let orders = self.ad_orders.read();
        let groups: Vec<GroupSettings> = self.groups.iter().map(|g| g.value().clone()).collect();
        let mut out = Vec::new();
        for o in orders.iter() {
            if !matches!(o.status.as_str(), AD_ORDER_ACTIVE | AD_ORDER_COMPLETED)
                || o.revenue_share_bps <= 0
                || o.target_chat.trim().is_empty()
            {
                continue;
            }
            if self.seen_txs.contains_key(&format!("adrev:order:{}", o.id)) {
                continue;
            }
            let target = o.target_chat.trim();
            let owner = if let Ok(chat_id) = target.parse::<i64>() {
                groups.iter().find(|g| g.chat_id == chat_id).map(|g| g.owner_tg_uid)
            } else if let Some(username) = target.strip_prefix('@') {
                groups
                    .iter()
                    .find(|g| {
                        g.chat_username
                            .as_deref()
                            .is_some_and(|u| u.trim_start_matches('@').eq_ignore_ascii_case(username))
                    })
                    .map(|g| g.owner_tg_uid)
            } else {
                None
            };
            let Some(beneficiary_uid) = owner.filter(|u| *u > 0) else {
                continue;
            };
            out.push(AdRevenueCandidate {
                order_id: o.id,
                slot_id: o.slot_id,
                slot_name: o.slot_name.clone(),
                target_chat: o.target_chat.clone(),
                beneficiary_uid,
                price_cents: o.price_cents,
                revenue_share_bps: o.revenue_share_bps,
            });
        }
        Ok(out)
    }

    async fn get_wallet(&self, tg_user_id: i64) -> Result<WalletAccount> {
        Ok(self
            .wallets
            .get(&tg_user_id)
            .map(|w| w.clone())
            .unwrap_or(WalletAccount {
                tg_user_id,
                ..Default::default()
            }))
    }

    async fn credit_ad_wallet(
        &self,
        tg_user_id: i64,
        cents: i64,
        tx_id: &str,
        memo: &str,
    ) -> Result<WalletAccount> {
        if cents <= 0 {
            return Err(SousouError::Internal("deposit amount must be positive".into()));
        }
        let _guard = self.money_lock.lock();
        if self.push_ledger(tx_id, tg_user_id, "usdt_deposit", BalanceKind::Ad, cents, memo) {
            let mut w = self.wallet_mut(tg_user_id);
            w.ad_balance_cents += cents;
            w.total_recharged_cents += cents;
        }
        Ok(self.wallet_mut(tg_user_id).clone())
    }

    async fn swap_earning_to_ad_balance(&self, tg_user_id: i64, cents: i64) -> Result<WalletAccount> {
        if cents <= 0 {
            return Err(SousouError::Internal("swap amount must be positive".into()));
        }
        let _guard = self.money_lock.lock();
        let updated = {
            let mut w = self.wallet_mut(tg_user_id);
            if w.earning_balance_cents < cents {
                return Err(SousouError::InsufficientBalance {
                    required: cents,
                    available: w.earning_balance_cents,
                });
            }
            w.earning_balance_cents -= cents;
            w.ad_balance_cents += cents;
            w.clone()
        };
        let swap_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.push_ledger(&format!("swap:{swap_id}:out"), tg_user_id, "earning_to_ad_swap", BalanceKind::Earning, -cents, "1:1 swap to ad balance");
        self.push_ledger(&format!("swap:{swap_id}:in"), tg_user_id, "earning_to_ad_swap", BalanceKind::Ad, cents, "1:1 swap from earnings");
        Ok(updated)
    }

    async fn record_search_log(
        &self,
        tg_user_id: Option<i64>,
        _source_group_id: Option<i64>,
        bot_username: &str,
        query: &str,
        _category: &str,
        result_count: usize,
        latency_ms: u64,
        _chat_type: &str,
    ) -> Result<()> {
        self.push_memory_search_log(
            tg_user_id,
            bot_username,
            query,
            result_count,
            latency_ms,
            None,
        );
        Ok(())
    }

    async fn record_search_log_ext(
        &self,
        tg_user_id: Option<i64>,
        source_group_id: Option<i64>,
        bot_username: &str,
        query: &str,
        category: &str,
        result_count: usize,
        latency_ms: u64,
        chat_type: &str,
        branch: &str,
        bot_profile: &str,
        section: &str,
        result_source: &str,
        search_task_id: Option<i64>,
    ) -> Result<()> {
        // M-9：这 7 个字段曾经全部被 `_` 前缀丢掉（memory 后端静默丢列），现在真正写入。
        self.push_memory_search_log_ext(
            tg_user_id,
            bot_username,
            query,
            result_count,
            latency_ms,
            search_task_id,
            MemSearchLogExt {
                source_group_id,
                category: category.to_string(),
                chat_type: chat_type.to_string(),
                branch: branch.to_string(),
                bot_profile: bot_profile.to_string(),
                section: section.to_string(),
                result_source: result_source.to_string(),
            },
        );
        Ok(())
    }

    async fn put_query_token(&self, token: &str, query: &str) -> Result<()> {
        self.settings.insert(format!("qtok:{token}"), serde_json::Value::String(query.to_string()));
        Ok(())
    }

    async fn get_query_token(&self, token: &str) -> Result<Option<String>> {
        Ok(self
            .settings
            .get(&format!("qtok:{token}"))
            .and_then(|v| v.as_str().map(str::to_string)))
    }

    async fn delete_query_token(&self, token: &str) -> Result<()> {
        // 交互令牌一次性消费：命中即从同一 `settings` map 移除，重复点击必然查不到。
        self.settings.remove(&format!("qtok:{token}"));
        Ok(())
    }

    async fn get_user_recent_queries(&self, tg_user_id: i64, limit: usize) -> Result<Vec<String>> {
        Ok(self
            .user_queries
            .get(&tg_user_id)
            .map(|v| v.iter().take(limit).cloned().collect())
            .unwrap_or_default())
    }

    async fn list_user_traffic_events(
        &self,
        tg_user_id: i64,
        since: Option<DateTime<Utc>>,
        limit: usize,
    ) -> Result<Vec<TrafficEvent>> {
        let mut rows: Vec<TrafficEvent> = self
            .traffic_events
            .read()
            .iter()
            .filter(|e| e.tg_user_id == Some(tg_user_id))
            .filter(|e| since.is_none_or(|s| e.occurred_at.or(e.received_at).is_some_and(|t| t >= s)))
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit.clamp(1, 5000));
        Ok(rows)
    }

    async fn get_documents_batch(&self, doc_ids: &[String]) -> Result<HashMap<String, IndexedDocument>> {
        let mut out = HashMap::new();
        for id in doc_ids {
            if let Some(doc) = self.docs.get(id) {
                out.insert(id.clone(), doc.clone());
            }
        }
        Ok(out)
    }

    async fn get_user_preference(&self, tg_user_id: i64) -> Result<Option<UserPreference>> {
        Ok(self.user_preferences.get(&tg_user_id).map(|p| p.clone()))
    }

    async fn upsert_user_preference(&self, pref: &UserPreference) -> Result<UserPreference> {
        let mut row = normalize_user_preference(pref.clone());
        row.updated_at = Some(Utc::now());
        self.user_preferences.insert(row.tg_user_id, row.clone());
        Ok(row)
    }

    async fn clear_user_preference(&self, tg_user_id: i64) -> Result<()> {
        self.user_preferences.remove(&tg_user_id);
        Ok(())
    }

    async fn get_user_session(&self, tg_user_id: i64, surface: &str) -> Result<Option<UserSession>> {
        Ok(self
            .user_sessions
            .read()
            .get(&(tg_user_id, surface.to_string()))
            .cloned())
    }

    async fn upsert_user_session(&self, session: &UserSession) -> Result<UserSession> {
        let mut row = session.clone();
        row.updated_at = Some(Utc::now());
        self.user_sessions
            .write()
            .insert((row.tg_user_id, row.surface.clone()), row.clone());
        Ok(row)
    }

    async fn upsert_annotations(&self, annotations: &[Annotation]) -> Result<usize> {
        let now = Utc::now();
        let mut rows = self.annotations.write();
        let mut next_id = rows.iter().map(|r| r.id).max().unwrap_or(0);
        let mut written = 0usize;
        for item in annotations {
            if item.key.trim().is_empty() || item.subject_id.trim().is_empty() {
                continue;
            }
            let active: Vec<(usize, Annotation)> = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    r.status == AnnotationStatus::Active
                        && r.subject_type == item.subject_type
                        && r.subject_id == item.subject_id
                        && r.key == item.key
                })
                .map(|(i, r)| (i, r.clone()))
                .collect();
            if active.iter().any(|(_, r)| {
                r.value == item.value
                    && r.source == item.source
                    && r.source_version == item.source_version
                    && r.evidence == item.evidence
                    && (r.confidence - item.confidence).abs() < f64::EPSILON
            }) {
                continue;
            }
            // 来源优先级守卫：低优先级不得覆盖高优先级 active；硬红线按 can_supersede 保护。
            if !active.is_empty() && !active.iter().all(|(_, r)| can_supersede(item, r)) {
                continue;
            }
            for (i, _) in &active {
                rows[*i].status = AnnotationStatus::Superseded;
                rows[*i].updated_at = Some(now);
            }
            next_id += 1;
            let mut row = item.clone();
            row.id = next_id;
            row.status = AnnotationStatus::Active;
            row.created_at = Some(now);
            row.updated_at = Some(now);
            rows.push(row);
            written += 1;
        }
        Ok(written)
    }

    async fn list_annotations(&self, subject_type: &str, subject_id: &str) -> Result<Vec<Annotation>> {
        let mut rows: Vec<Annotation> = self
            .annotations
            .read()
            .iter()
            .filter(|r| {
                r.status == AnnotationStatus::Active
                    && r.subject_type.as_str() == subject_type
                    && r.subject_id == subject_id
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(rows)
    }

    async fn retire_annotations_except(
        &self,
        subject_type: &str,
        subject_id: &str,
        source: AnnotationSource,
        keep_keys: &[String],
    ) -> Result<usize> {
        let now = Utc::now();
        let keep: HashSet<&str> = keep_keys.iter().map(String::as_str).collect();
        let mut rows = self.annotations.write();
        let mut retired = 0usize;
        for row in rows.iter_mut() {
            if row.status == AnnotationStatus::Active
                && row.subject_type.as_str() == subject_type
                && row.subject_id == subject_id
                && row.source == source
                && !keep.contains(row.key.as_str())
            {
                row.status = AnnotationStatus::Retired;
                row.updated_at = Some(now);
                retired += 1;
            }
        }
        Ok(retired)
    }

    async fn get_metrics(&self) -> Result<SystemMetrics> {
        let total_videos = self
            .docs
            .iter()
            .filter(|d| d.value().doc_kind == DocKind::Video)
            .count();
        let queued = self
            .crawl_queue
            .read()
            .iter()
            .filter(|x| x.state == "queued")
            .count();
        let healthy_accounts = self
            .accounts
            .iter()
            .filter(|a| a.value().status == "healthy")
            .count();
        let active_ads = self.ads.iter().filter(|a| a.value().is_active).count();

        let (crawl_indexed, crawl_rejected, crawl_failed) = {
            let q = self.crawl_queue.read();
            let count = |state: &str| q.iter().filter(|x| x.state == state).count();
            (count("indexed"), count("rejected"), count("failed"))
        };
        let ingest = self.ingest_metrics.lock().clone();
        let active_publish_lock = self.get_publish_lock(PUBLISH_LOCK_KEY_LEXICAL).await?;
        let (mut se_queued, mut se_processing, mut se_done, mut se_failed, mut se_retried) =
            (0usize, 0usize, 0usize, 0usize, 0usize);
        let mut se_latest: Option<DateTime<Utc>> = None;
        let mut se_last_error = String::new();
        for job in self
            .bot_jobs
            .read()
            .iter()
            .filter(|j| j.job_kind == SIDE_EFFECT_JOB_KIND)
        {
            match job.state.as_str() {
                "queued" => se_queued += 1,
                "processing" => se_processing += 1,
                "done" => se_done += 1,
                "failed" => se_failed += 1,
                _ => {}
            }
            if job.attempts > 1 {
                se_retried += 1;
            }
            if !job.last_error.trim().is_empty() {
                let at = job
                    .updated_at
                    .as_ref()
                    .or(job.created_at.as_ref())
                    .cloned()
                    .unwrap_or_else(Utc::now);
                if se_latest.as_ref().map_or(true, |prev| at >= *prev) {
                    se_latest = Some(at);
                    se_last_error = job.last_error.clone();
                }
            }
        }
        let mut adapter_health: Vec<AdapterHealth> =
            self.adapter_health.read().values().cloned().collect();
        adapter_health.sort_by(|a, b| a.adapter_key.cmp(&b.adapter_key));
        Ok(SystemMetrics {
            adapter_health,
            total_peers: self.peers.len(),
            total_documents: self.docs.len(),
            total_videos,
            queued_crawl_tasks: queued,
            healthy_crawler_accounts: healthy_accounts,
            active_ad_campaigns: active_ads,
            queries_today: {
                // 北京自然日当天计数；日期不是今天就当作 0（跨天未重置时）。
                let q = self.queries_today.lock();
                if q.0 == beijing_day(Utc::now()) {
                    q.1
                } else {
                    0
                }
            },
            crawl_indexed,
            crawl_rejected,
            crawl_failed,
            active_publish_lock,
            ingest,
            side_effect: SideEffectMetrics {
                queued: se_queued,
                processing: se_processing,
                done: se_done,
                failed: se_failed,
                retried: se_retried,
                last_error: se_last_error,
            },
        })
    }

    // ------------------------------------------------------------------
    // Admin console
    // ------------------------------------------------------------------

    async fn list_ads_admin(&self, audit_status: Option<&str>, limit: usize) -> Result<Vec<AdCampaign>> {
        let mut ads: Vec<AdCampaign> = self
            .ads
            .iter()
            .filter(|a| audit_status.map(|st| a.audit_status == st).unwrap_or(true))
            .map(|a| self.with_effective_spend(a.value()))
            .collect();
        ads.sort_by(|a, b| b.id.cmp(&a.id));
        ads.truncate(limit);
        Ok(ads)
    }

    async fn get_ad_campaign(&self, id: i64) -> Result<Option<AdCampaign>> {
        Ok(self.ads.get(&id).map(|a| self.with_effective_spend(a.value())))
    }

    async fn review_ad_campaign(&self, id: i64, approve: bool, note: &str) -> Result<Option<AdCampaign>> {
        let Some(mut ad) = self.ads.get_mut(&id) else {
            return Ok(None);
        };
        ad.audit_status = if approve { "approved" } else { "rejected" }.to_string();
        ad.review_note = note.to_string();
        drop(ad);
        self.get_ad_campaign(id).await
    }

    async fn set_ad_active(&self, id: i64, active: bool) -> Result<Option<AdCampaign>> {
        let Some(mut ad) = self.ads.get_mut(&id) else {
            return Ok(None);
        };
        ad.is_active = active;
        drop(ad);
        self.get_ad_campaign(id).await
    }

    async fn create_payment_order(&self, order: &PaymentOrder) -> Result<()> {
        // X-14：同一 order_id 重复写入是「覆盖」语义（PG 侧用 `ON CONFLICT (order_id) DO UPDATE`
        // 对齐）。`DashMap::insert` 天然幂等，重试/重放都返回 Ok。
        //
        // 注意：memory 后端**不**模拟 migration 0064 的 partial unique index
        // `(tg_user_id, provider, amount_cents) WHERE status IN ('created','pending')
        //  AND payment_url IS NOT NULL`。那条并发防线是 PostgreSQL 侧独有的（内存后端没有
        // 唯一约束/事务层可以拒绝写入）；而 `PaymentService::create_order` 里的「重读既有
        // open 单」分支在内存后端下永远走不到 —— 这也是期望的行为：内存后端下
        // `find_open_payment_order` 的先后顺序由 DashMap 的锁保证，同一 amount 的两次并发
        // 下单仍可能各建一单，但那只影响 tests/demo，不影响生产（生产走 PG）。
        self.payment_orders.insert(order.order_id.clone(), order.clone());
        Ok(())
    }

    async fn get_payment_order_by_order_id(&self, order_id: &str) -> Result<Option<PaymentOrder>> {
        Ok(self.payment_orders.get(order_id).map(|o| o.clone()))
    }

    async fn update_payment_order_created(
        &self,
        order_id: &str,
        trade_id: &str,
        payment_url: &str,
        receive_address: Option<&str>,
        actual_amount_usdt: Option<f64>,
        expires_at: Option<DateTime<Utc>>,
        raw: &serde_json::Value,
    ) -> Result<()> {
        let _ = actual_amount_usdt;
        if let Some(mut order) = self.payment_orders.get_mut(order_id) {
            order.trade_id = Some(trade_id.to_string());
            order.payment_url = Some(payment_url.to_string());
            order.receive_address = receive_address.map(str::to_string);
            order.status = "pending".to_string();
            order.raw_create = Some(raw.clone());
            order.expires_at = expires_at;
        }
        Ok(())
    }

    async fn settle_payment_order(
        &self,
        order_id: &str,
        trade_id: &str,
        credit_cents: i64,
        block_transaction_id: Option<&str>,
        raw_callback: &str,
    ) -> Result<PaymentOrder> {
        if credit_cents <= 0 {
            return Err(SousouError::Internal("payment credit must be positive".into()));
        }
        let _guard = self.money_lock.lock();
        let mut order = self
            .payment_orders
            .get(order_id)
            .map(|o| o.clone())
            .ok_or_else(|| SousouError::NotFound(format!("payment order {order_id}")))?;
        if order.status == "paid" {
            return Ok(order);
        }
        if let Some(existing) = &order.trade_id {
            if existing != trade_id {
                return Err(SousouError::Internal("payment trade_id mismatch".into()));
            }
        }
        let tx_id = format!("epusdt:{}", trade_id);
        // X-15：用 push_ledger 的「首次插入才为 true」语义（对应 PG insert_ledger 的 fresh），
        // 只有真的新记一笔账才加余额 —— 以前先手动插 seen_txs 再 bump_ledger（合并语义），
        // 同一 trade_id 二次结算会把余额加两遍而账本行被合并成一笔（金额掩盖重复）。
        if self.push_ledger(
            &tx_id,
            order.tg_user_id,
            "usdt_deposit",
            BalanceKind::Ad,
            credit_cents,
            &format!("{} recharge {}", order.provider, trade_id),
        ) {
            let mut wallet = self.wallet_mut(order.tg_user_id);
            wallet.ad_balance_cents += credit_cents;
            wallet.total_recharged_cents += credit_cents;
        }
        order.status = "paid".to_string();
        order.trade_id = Some(trade_id.to_string());
        order.paid_cents = credit_cents;
        if let Some(block) = block_transaction_id {
            order.block_transaction_id = Some(block.to_string());
        }
        order.raw_callback = serde_json::from_str(raw_callback).ok();
        order.paid_at = Some(Utc::now());
        self.payment_orders.insert(order_id.to_string(), order.clone());
        Ok(order)
    }

    async fn fail_payment_order(&self, order_id: &str, error: &str) -> Result<()> {
        if let Some(mut order) = self.payment_orders.get_mut(order_id) {
            if order.status != "paid" {
                order.status = "failed".to_string();
                order.error = Some(error.to_string());
            }
        }
        Ok(())
    }

    async fn list_payment_orders_for_user(&self, tg_user_id: i64, limit: usize) -> Result<Vec<PaymentOrder>> {
        let mut orders: Vec<PaymentOrder> = self
            .payment_orders
            .iter()
            .filter(|o| o.tg_user_id == tg_user_id)
            .map(|o| o.clone())
            .collect();
        orders.sort_by_key(|o| std::cmp::Reverse(o.created_at));
        orders.truncate(limit);
        Ok(orders)
    }

    async fn find_open_payment_order(&self, tg_user_id: i64, provider: &str) -> Result<Option<PaymentOrder>> {
        let now = Utc::now();
        let mut best: Option<PaymentOrder> = None;
        for order in self.payment_orders.iter() {
            let o = order.value();
            let open = o.tg_user_id == tg_user_id
                && o.provider == provider
                && (o.status == "created" || o.status == "pending")
                && o.payment_url.is_some()
                && o.expires_at.map(|t| t > now).unwrap_or(true)
                && o.created_at > now - Duration::minutes(15);
            if open && best.as_ref().map(|b| o.created_at > b.created_at).unwrap_or(true) {
                best = Some(o.clone());
            }
        }
        Ok(best)
    }

    async fn expire_stale_payment_orders(&self) -> Result<usize> {
        let now = Utc::now();
        let mut expired = 0usize;
        for mut entry in self.payment_orders.iter_mut() {
            let o = entry.value_mut();
            if o.status != "created" && o.status != "pending" {
                continue;
            }
            let past_deadline = o.expires_at.map(|t| t < now).unwrap_or(false);
            let too_old = o.created_at < now - Duration::minutes(15);
            if past_deadline || too_old {
                o.status = "expired".to_string();
                expired += 1;
            }
        }
        Ok(expired)
    }

    async fn mark_payment_order_expired(&self, order_id: &str) -> Result<()> {
        if let Some(mut order) = self.payment_orders.get_mut(order_id) {
            if order.status == "created" || order.status == "pending" {
                order.status = "expired".to_string();
            }
        }
        Ok(())
    }

    async fn list_pending_payment_orders(&self, limit: usize) -> Result<Vec<PaymentOrder>> {
        let mut orders: Vec<PaymentOrder> = self
            .payment_orders
            .iter()
            .filter(|o| o.status == "pending" && o.trade_id.is_some())
            .map(|o| o.clone())
            .collect();
        orders.sort_by_key(|o| o.created_at);
        orders.truncate(limit);
        Ok(orders)
    }

    async fn list_payment_orders(&self, limit: usize) -> Result<Vec<PaymentOrder>> {
        let mut orders: Vec<PaymentOrder> = self.payment_orders.iter().map(|o| o.clone()).collect();
        orders.sort_by_key(|o| std::cmp::Reverse(o.created_at));
        orders.truncate(limit);
        Ok(orders)
    }

    /// 全量充值订单汇总（不受 limit 截断）：订单数 / 待支付 / 已支付 / 已支付实收合计。
    async fn payment_orders_summary(&self) -> Result<PaymentOrdersSummary> {
        let mut out = PaymentOrdersSummary::default();
        for o in self.payment_orders.iter() {
            out.total += 1;
            if o.status == "pending" {
                out.pending += 1;
            } else if o.status == "paid" {
                out.paid += 1;
                out.paid_cents += o.paid_cents;
            }
        }
        Ok(out)
    }

    async fn adjust_wallet(
        &self,
        tg_user_id: i64,
        balance: BalanceKind,
        delta_cents: i64,
        tx_id: &str,
        memo: &str,
    ) -> Result<WalletAccount> {
        if delta_cents == 0 {
            return Err(SousouError::Internal("adjustment amount must be non-zero".into()));
        }
        let _guard = self.money_lock.lock();
        if self.seen_txs.contains_key(tx_id) {
            return Ok(self.wallet_mut(tg_user_id).clone());
        }
        {
            let mut w = self.wallet_mut(tg_user_id);
            let available = match balance {
                BalanceKind::Ad => w.ad_balance_cents,
                BalanceKind::Earning => w.earning_balance_cents,
            };
            if available + delta_cents < 0 {
                return Err(SousouError::InsufficientBalance {
                    required: -delta_cents,
                    available,
                });
            }
            match balance {
                BalanceKind::Ad => {
                    w.ad_balance_cents += delta_cents;
                    w.total_recharged_cents += delta_cents.max(0);
                }
                BalanceKind::Earning => w.earning_balance_cents += delta_cents,
            }
        }
        let kind = if delta_cents > 0 { "admin_credit" } else { "admin_debit" };
        self.push_ledger(tx_id, tg_user_id, kind, balance, delta_cents, memo);
        Ok(self.wallet_mut(tg_user_id).clone())
    }

    async fn list_wallets(&self, limit: usize) -> Result<Vec<WalletAccount>> {
        let mut all: Vec<WalletAccount> = self.wallets.iter().map(|w| w.clone()).collect();
        all.sort_by_key(|w| std::cmp::Reverse(w.ad_balance_cents + w.earning_balance_cents));
        all.truncate(limit);
        Ok(all)
    }

    async fn list_search_users(&self, limit: usize) -> Result<Vec<(i64, i64, DateTime<Utc>)>> {
        let mut users: HashMap<i64, (i64, DateTime<Utc>)> = HashMap::new();
        for log in self.search_logs.read().iter() {
            let Some(uid) = log.tg_user_id else { continue };
            let entry = users.entry(uid).or_insert((0, log.at));
            entry.0 += 1;
            if log.at > entry.1 {
                entry.1 = log.at;
            }
        }
        let mut rows: Vec<(i64, i64, DateTime<Utc>)> = users
            .into_iter()
            .map(|(uid, (count, last))| (uid, count, last))
            .collect();
        rows.sort_by(|a, b| b.2.cmp(&a.2).then(b.1.cmp(&a.1)));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn list_user_channels(&self) -> Result<HashMap<i64, String>> {
        let epoch = DateTime::<Utc>::from_timestamp(0, 0)
            .expect("unix epoch is a valid timestamp");
        let mut latest: HashMap<i64, (DateTime<Utc>, String)> = HashMap::new();
        let consider = |uid: i64, bot: &str, at: DateTime<Utc>, out: &mut HashMap<i64, (DateTime<Utc>, String)>| {
            if uid <= 0 || bot.is_empty() {
                return;
            }
            let replace = out.get(&uid).map(|(cur, _)| at > *cur).unwrap_or(true);
            if replace {
                out.insert(uid, (at, bot.to_string()));
            }
        };
        for log in self.search_logs.read().iter() {
            if let Some(uid) = log.tg_user_id {
                consider(uid, &log.bot_username, log.at, &mut latest);
            }
        }
        for task in self.search_tasks.read().iter() {
            if let Some(uid) = task.tg_user_id {
                let at = task.created_at.or(task.updated_at).unwrap_or(epoch);
                consider(uid, &task.bot_username, at, &mut latest);
            }
        }
        for review in self.admission_reviews.read().iter() {
            if review.submitted_by > 0 && !review.source_bot_username.is_empty() {
                let at = review.updated_at.or(review.created_at).unwrap_or(epoch);
                consider(
                    review.submitted_by,
                    &review.source_bot_username,
                    at,
                    &mut latest,
                );
            }
        }
        Ok(latest
            .into_iter()
            .map(|(uid, (_, bot))| (uid, bot))
            .collect())
    }

    async fn list_user_bans(&self) -> Result<Vec<UserBan>> {
        Ok(self.user_bans.read().clone())
    }

    async fn get_user_ban(&self, tg_user_id: i64) -> Result<Option<UserBan>> {
        Ok(self
            .user_bans
            .read()
            .iter()
            .find(|b| b.tg_user_id == tg_user_id && b.active)
            .cloned())
    }

    async fn upsert_user_ban(&self, ban: &UserBan) -> Result<UserBan> {
        let now = Utc::now();
        let mut rows = self.user_bans.write();
        if let Some(existing) = rows.iter_mut().find(|b| b.tg_user_id == ban.tg_user_id) {
            let was_active = existing.active;
            existing.active = ban.active;
            existing.reason = ban.reason.clone();
            existing.banned_by = ban.banned_by.clone();
            if ban.active && !was_active {
                existing.banned_at = Some(now);
            }
            existing.updated_at = Some(now);
            return Ok(existing.clone());
        }
        let row = UserBan {
            tg_user_id: ban.tg_user_id,
            active: ban.active,
            reason: ban.reason.clone(),
            banned_by: ban.banned_by.clone(),
            banned_at: if ban.active { Some(now) } else { None },
            updated_at: Some(now),
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn list_wallet_transactions(&self, tg_user_id: Option<i64>, limit: usize) -> Result<Vec<WalletTransaction>> {
        Ok(self
            .ledger
            .read()
            .iter()
            .rev()
            .filter(|t| tg_user_id.map(|u| t.tg_user_id == u).unwrap_or(true))
            .take(limit)
            .cloned()
            .collect())
    }

    async fn get_referral(&self, invitee_uid: i64) -> Result<Option<Referral>> {
        Ok(self.referrals.read().get(&invitee_uid).cloned())
    }

    async fn bind_referral(&self, referral: &Referral) -> Result<bool> {
        let mut map = self.referrals.write();
        if map.contains_key(&referral.invitee_uid) {
            return Ok(false);
        }
        map.insert(referral.invitee_uid, referral.clone());
        Ok(true)
    }

    async fn user_has_search_activity(&self, tg_user_id: i64) -> Result<bool> {
        Ok(self
            .search_tasks
            .read()
            .iter()
            .any(|t| t.tg_user_id == Some(tg_user_id)))
    }

    async fn count_earning_events(&self, beneficiary_uid: i64, tx_kind: &str, source_ref: &str) -> Result<i64> {
        Ok(self
            .ledger
            .read()
            .iter()
            .filter(|t| {
                t.tg_user_id == beneficiary_uid
                    && t.tx_kind == tx_kind
                    && t.source_ref == source_ref
                    && t.balance_kind == "earning"
                    && t.amount_cents > 0
            })
            .count() as i64)
    }

    async fn credit_earning(&self, req: &EarningCreditRequest) -> Result<EarningCreditOutcome> {
        if req.amount_cents <= 0 {
            return Err(SousouError::Internal("earning amount must be positive".into()));
        }
        if req.beneficiary_uid <= 0 {
            return Err(SousouError::Internal("earning beneficiary must be positive".into()));
        }
        if req.tx_id.trim().is_empty() {
            return Err(SousouError::Internal("earning tx_id must not be empty".into()));
        }
        if !is_earning_tx_kind(&req.tx_kind) {
            return Err(SousouError::Internal(format!("unsupported earning tx_kind: {}", req.tx_kind)));
        }
        let has_caps = req.user_daily_cap_cents.is_some()
            || req.user_lifetime_cap_cents.is_some()
            || req.global_daily_cap_cents.is_some();
        if has_caps && req.earning_day.is_none() {
            return Err(SousouError::Internal("earning caps require earning_day".into()));
        }
        let _guard = self.money_lock.lock();
        if self.seen_txs.contains_key(&req.tx_id) {
            return Ok(EarningCreditOutcome::Duplicate);
        }
        {
            let ledger = self.ledger.read();
            if let Some(cap) = req.user_daily_cap_cents {
                let day = req.earning_day.expect("checked earning_day");
                let spent: i64 = ledger
                    .iter()
                    .filter(|t| {
                        t.tg_user_id == req.beneficiary_uid
                            && t.tx_kind == req.tx_kind
                            && t.balance_kind == "earning"
                            && t.amount_cents > 0
                            && t.earning_day == Some(day)
                    })
                    .map(|t| t.amount_cents)
                    .sum();
                if spent.saturating_add(req.amount_cents) > cap {
                    return Ok(EarningCreditOutcome::Capped);
                }
            }
            if let Some(cap) = req.user_lifetime_cap_cents {
                let spent: i64 = ledger
                    .iter()
                    .filter(|t| {
                        t.tg_user_id == req.beneficiary_uid
                            && t.tx_kind == req.tx_kind
                            && t.balance_kind == "earning"
                            && t.amount_cents > 0
                    })
                    .map(|t| t.amount_cents)
                    .sum();
                if spent.saturating_add(req.amount_cents) > cap {
                    return Ok(EarningCreditOutcome::Capped);
                }
            }
            if let Some(cap) = req.global_daily_cap_cents {
                let day = req.earning_day.expect("checked earning_day");
                let spent: i64 = ledger
                    .iter()
                    .filter(|t| {
                        t.tx_kind == req.tx_kind
                            && t.balance_kind == "earning"
                            && t.amount_cents > 0
                            && t.earning_day == Some(day)
                    })
                    .map(|t| t.amount_cents)
                    .sum();
                if spent.saturating_add(req.amount_cents) > cap {
                    return Ok(EarningCreditOutcome::Capped);
                }
            }
        }
        {
            let mut w = self.wallet_mut(req.beneficiary_uid);
            w.earning_balance_cents += req.amount_cents;
            w.total_earned_cents += req.amount_cents;
        }
        if !self.push_ledger_src(
            &req.tx_id,
            req.beneficiary_uid,
            &req.tx_kind,
            BalanceKind::Earning,
            req.amount_cents,
            &req.memo,
            &req.source_ref,
            req.earning_day,
        ) {
            // Should be unreachable under money_lock; keep the wallet untouched if it happens.
            let mut w = self.wallet_mut(req.beneficiary_uid);
            w.earning_balance_cents -= req.amount_cents;
            w.total_earned_cents -= req.amount_cents;
            return Ok(EarningCreditOutcome::Duplicate);
        }
        Ok(EarningCreditOutcome::Credited)
    }

    async fn sum_earning_by_kind(&self, beneficiary_uid: i64) -> Result<HashMap<String, i64>> {
        let mut out: HashMap<String, i64> = HashMap::new();
        for t in self
            .ledger
            .read()
            .iter()
            .filter(|t| t.tg_user_id == beneficiary_uid && t.balance_kind == "earning")
        {
            *out.entry(t.tx_kind.clone()).or_insert(0) += t.amount_cents;
        }
        Ok(out)
    }

    async fn list_pending_invite_rewards(&self, valid_within_days: i64) -> Result<Vec<InviteRewardCandidate>> {
        let days = valid_within_days.clamp(1, 90);
        let referrals: Vec<Referral> = self.referrals.read().values().cloned().collect();
        let tasks = self.search_tasks.read();
        let valid_invitee = |r: &Referral| {
            tasks.iter().any(|t| {
                t.tg_user_id == Some(r.invitee_uid)
                    && t.status == "done"
                    && t.result_count > 0
                    && !t.keyword.trim().is_empty()
                    && matches!(t.entry_kind.as_str(), "bot_private" | "own_search_group" | "miniapp")
                    && t.created_at.map(|at| {
                        at >= r.created_at && at <= r.created_at + Duration::days(days)
                    }).unwrap_or(false)
            })
        };
        let mut out = Vec::new();
        for r in referrals {
            if r.inviter_uid > 0 && r.inviter_uid != r.invitee_uid && valid_invitee(&r) {
                let tx_id = format!("invite:l1:{}:{}", r.inviter_uid, r.invitee_uid);
                if !self.seen_txs.contains_key(&tx_id) {
                    out.push(InviteRewardCandidate {
                        invitee_uid: r.invitee_uid,
                        beneficiary_uid: r.inviter_uid,
                        level: 1,
                    });
                }
            }
            if let Some(grand) = r.grand_uid {
                if grand > 0 && grand != r.invitee_uid && grand != r.inviter_uid && valid_invitee(&r) {
                    let tx_id = format!("invite:l2:{}:{}", grand, r.invitee_uid);
                    if !self.seen_txs.contains_key(&tx_id) {
                        out.push(InviteRewardCandidate {
                            invitee_uid: r.invitee_uid,
                            beneficiary_uid: grand,
                            level: 2,
                        });
                    }
                }
            }
        }
        out.sort_by_key(|c| (c.level, c.beneficiary_uid, c.invitee_uid));
        Ok(out)
    }

    async fn list_search_reward_candidates(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<SearchRewardCandidate>> {
        let referrals: Vec<Referral> = self.referrals.read().values().cloned().collect();
        let tasks = self.search_tasks.read();
        let mut out = Vec::new();
        for r in referrals {
            let n = tasks
                .iter()
                .filter(|t| {
                    t.tg_user_id == Some(r.invitee_uid)
                        && t.status == "done"
                        && t.result_count > 0
                        && !t.keyword.trim().is_empty()
                        && matches!(t.entry_kind.as_str(), "bot_private" | "own_search_group" | "miniapp")
                        && t.created_at.map(|at| at >= r.created_at && at >= start && at < end).unwrap_or(false)
                })
                .count() as i64;
            if n > 0 {
                out.push(SearchRewardCandidate {
                    invitee_uid: r.invitee_uid,
                    inviter_uid: r.inviter_uid,
                    grand_uid: r.grand_uid,
                    valid_searches: n,
                });
            }
        }
        Ok(out)
    }

    async fn list_group_uv_reward_candidates(
        &self,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> Result<Vec<GroupUvRewardCandidate>> {
        let groups: Vec<GroupSettings> = self.groups.iter().map(|g| g.value().clone()).collect();
        let tasks = self.search_tasks.read();
        let mut out = Vec::new();
        for g in groups {
            if g.owner_tg_uid <= 0 {
                continue;
            }
            let mut users = HashSet::new();
            for t in tasks.iter() {
                if t.source_group_id != Some(g.chat_id)
                    || t.entry_kind != "own_search_group"
                    || t.status != "done"
                    || t.result_count <= 0
                    || t.keyword.trim().is_empty()
                {
                    continue;
                }
                let Some(uid) = t.tg_user_id else { continue };
                if uid <= 0 || uid == g.owner_tg_uid {
                    continue;
                }
                let Some(at) = t.created_at else { continue };
                if at >= start && at < end {
                    users.insert(uid);
                }
            }
            if !users.is_empty() {
                out.push(GroupUvRewardCandidate {
                    group_id: g.chat_id,
                    owner_tg_uid: g.owner_tg_uid,
                    unique_searchers: users.len() as i64,
                });
            }
        }
        Ok(out)
    }

    async fn finance_summary(&self) -> Result<FinanceSummary> {
        let today = Self::today();
        let mut out = FinanceSummary::default();
        for w in self.wallets.iter() {
            out.total_ad_balance_cents += w.ad_balance_cents;
            out.total_earning_balance_cents += w.earning_balance_cents;
            out.total_recharged_cents += w.total_recharged_cents;
        }
        out.ad_spend_today_cents = self
            .ledger
            .read()
            .iter()
            // `today` 已是北京自然日，时间戳要按同一时区归日后再比。
            .filter(|t| t.tx_kind == "ad_spend" && beijing_day(t.created_at) == today)
            .map(|t| -t.amount_cents)
            .sum();
        for w in self.withdrawals.read().iter().filter(|w| w.status == "pending") {
            out.pending_withdrawals += 1;
            out.pending_withdrawal_cents += w.amount_cents;
        }
        out.pending_ad_reviews = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| o.status == AD_ORDER_PENDING_REVIEW)
            .count() as i64;
        out.pending_ad_dispatch = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| o.status == AD_ORDER_DISPATCHING)
            .count() as i64;
        out.ad_delivery_issues = self
            .ad_orders
            .read()
            .iter()
            .filter(|o| o.status == AD_ORDER_DELIVERY_ISSUE)
            .count() as i64;
        out.open_reports = self.reports.read().iter().filter(|r| r.status == "open").count() as i64;
        out.pending_peer_reviews = self
            .admission_reviews
            .read()
            .iter()
            .filter(|r| matches!(r.flow_status.as_str(), "pending_review" | "pending_rating"))
            .count() as i64;
        Ok(out)
    }

    async fn create_withdrawal(
        &self,
        tg_user_id: i64,
        amount_cents: i64,
        chain: &str,
        address: &str,
    ) -> Result<WithdrawalRequest> {
        if amount_cents <= 0 {
            return Err(SousouError::Internal("withdrawal amount must be positive".into()));
        }
        let _guard = self.money_lock.lock();
        {
            let mut w = self.wallet_mut(tg_user_id);
            if w.earning_balance_cents < amount_cents {
                return Err(SousouError::InsufficientBalance {
                    required: amount_cents,
                    available: w.earning_balance_cents,
                });
            }
            w.earning_balance_cents -= amount_cents;
        }
        let req = WithdrawalRequest {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            tg_user_id,
            amount_cents,
            chain: chain.to_string(),
            address: address.to_string(),
            status: "pending".into(),
            payout_tx_hash: None,
            reject_reason: None,
            created_at: Utc::now(),
            processed_at: None,
        };
        self.withdrawals.write().push(req.clone());
        self.push_ledger(
            &format!("withdraw:{}", req.id),
            tg_user_id,
            "withdraw_request",
            BalanceKind::Earning,
            -amount_cents,
            &format!("withdrawal #{} to {} {}", req.id, chain, address),
        );
        Ok(req)
    }

    async fn list_withdrawals(&self, status: Option<&str>, tg_user_id: Option<i64>, limit: usize) -> Result<Vec<WithdrawalRequest>> {
        let mut out: Vec<WithdrawalRequest> = self
            .withdrawals
            .read()
            .iter()
            .filter(|w| status.map(|s| w.status == s).unwrap_or(true))
            .filter(|w| tg_user_id.map(|u| w.tg_user_id == u).unwrap_or(true))
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            (a.status != "pending")
                .cmp(&(b.status != "pending"))
                .then(b.created_at.cmp(&a.created_at))
                // 与 PG `ORDER BY ..., created_at DESC, id DESC` 对齐：新 id 在前。
                .then(b.id.cmp(&a.id))
        });
        out.truncate(limit);
        Ok(out)
    }

    async fn complete_withdrawal(&self, id: i64, payout_tx_hash: &str) -> Result<WithdrawalRequest> {
        let _guard = self.money_lock.lock();
        let mut list = self.withdrawals.write();
        let Some(w) = list.iter_mut().find(|w| w.id == id && w.status == "pending") else {
            return Err(SousouError::NotFound(format!("pending withdrawal #{id}")));
        };
        w.status = "paid".into();
        w.payout_tx_hash = Some(payout_tx_hash.to_string());
        w.processed_at = Some(Utc::now());
        Ok(w.clone())
    }

    async fn reject_withdrawal(&self, id: i64, reason: &str) -> Result<WithdrawalRequest> {
        let _guard = self.money_lock.lock();
        let req = {
            let mut list = self.withdrawals.write();
            let Some(w) = list.iter_mut().find(|w| w.id == id && w.status == "pending") else {
                return Err(SousouError::NotFound(format!("pending withdrawal #{id}")));
            };
            w.status = "rejected".into();
            w.reject_reason = Some(reason.to_string());
            w.processed_at = Some(Utc::now());
            w.clone()
        };
        self.wallet_mut(req.tg_user_id).earning_balance_cents += req.amount_cents;
        self.push_ledger(
            &format!("withdraw_refund:{id}"),
            req.tg_user_id,
            "withdraw_refund",
            BalanceKind::Earning,
            req.amount_cents,
            &format!("withdrawal #{id} rejected: {reason}"),
        );
        Ok(req)
    }

    async fn create_report(&self, reporter_uid: Option<i64>, target: &str, reason: &str) -> Result<i64> {
        self.create_moderation_event(
            "report",
            reporter_uid,
            target,
            reason,
            serde_json::json!({}),
        )
        .await
    }

    async fn create_moderation_event(
        &self,
        event_type: &str,
        reporter_uid: Option<i64>,
        target: &str,
        reason: &str,
        snapshot: serde_json::Value,
    ) -> Result<i64> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.reports.write().push(ContentReport {
            id,
            reporter_uid,
            target: target.to_string(),
            reason: reason.to_string(),
            status: "open".into(),
            resolution: None,
            created_at: Utc::now(),
            resolved_at: None,
            event_type: if event_type.trim().is_empty() {
                "report".to_string()
            } else {
                event_type.trim().to_string()
            },
            snapshot,
        });
        Ok(id)
    }

    async fn list_reports(&self, status: Option<&str>, limit: usize) -> Result<Vec<ContentReport>> {
        Ok(self
            .reports
            .read()
            .iter()
            .rev()
            .filter(|r| status.map(|s| r.status == s).unwrap_or(true))
            .take(limit)
            .cloned()
            .collect())
    }

    async fn get_report(&self, id: i64) -> Result<Option<ContentReport>> {
        Ok(self.reports.read().iter().find(|r| r.id == id).cloned())
    }

    async fn resolve_report(&self, id: i64, status: &str, resolution: &str) -> Result<Option<ContentReport>> {
        let mut list = self.reports.write();
        let Some(r) = list.iter_mut().find(|r| r.id == id) else {
            return Ok(None);
        };
        r.status = status.to_string();
        r.resolution = Some(resolution.to_string());
        r.resolved_at = Some(Utc::now());
        Ok(Some(r.clone()))
    }

    async fn remove_blacklist_rule(&self, id: i64) -> Result<bool> {
        let removed = {
            let mut rules = self.blacklist.write();
            let Some(pos) = rules.iter().position(|r| r.0 == id) else {
                return Ok(false);
            };
            rules.remove(pos)
        };
        let (_, rule_type, pattern, _) = removed;
        let uname = pattern.trim_start_matches('@').to_ascii_lowercase();
        for mut p in self.peers.iter_mut() {
            let hit = match rule_type.as_str() {
                "peer_id" => p.id.to_string() == pattern,
                "username" => p.username.as_deref().map(|u| u.to_ascii_lowercase()) == Some(uname.clone()),
                _ => false,
            };
            if hit && p.status == PEER_STATUS_HIDDEN {
                p.status = PEER_STATUS_INDEXED.into();
            }
        }
        Ok(true)
    }

    async fn set_peer_status(&self, peer_id: i64, status: &str) -> Result<bool> {
        let Some(mut p) = self.peers.get_mut(&peer_id) else {
            return Ok(false);
        };
        p.status = status.to_string();
        Ok(true)
    }

    async fn set_document_status(&self, doc_id: &str, status: &str) -> Result<bool> {
        let Some(mut d) = self.docs.get_mut(doc_id) else {
            return Ok(false);
        };
        d.status = status.to_string();
        Ok(true)
    }

    async fn hidden_document_ids(&self, doc_ids: &[String]) -> Result<std::collections::HashSet<String>> {
        let mut out = std::collections::HashSet::new();
        for id in doc_ids {
            if let Some(d) = self.docs.get(id) {
                if d.status == PEER_STATUS_HIDDEN {
                    out.insert(id.clone());
                }
            }
        }
        Ok(out)
    }

    async fn get_user_profiles(&self, tg_user_ids: &[i64]) -> Result<HashMap<i64, TgUserProfile>> {
        let mut out = HashMap::new();
        for id in tg_user_ids {
            if let Some(p) = self.user_profiles.get(id) {
                out.insert(*id, p.clone());
            }
        }
        Ok(out)
    }

    async fn upsert_user_profile(&self, profile: &TgUserProfile) -> Result<()> {
        let mut entry = self.user_profiles.entry(profile.tg_user_id).or_default();
        let uname = profile.username.trim().trim_start_matches('@');
        if !uname.is_empty() {
            entry.username = uname.to_string();
        }
        let nick = profile.nickname.trim();
        if !nick.is_empty() {
            entry.nickname = nick.to_string();
        }
        entry.tg_user_id = profile.tg_user_id;
        Ok(())
    }
    async fn set_peer_tier(
        &self,
        peer_id: i64,
        tier: &str,
        since: Option<DateTime<Utc>>,
    ) -> Result<bool> {
        let Some(mut p) = self.peers.get_mut(&peer_id) else {
            return Ok(false);
        };
        p.tier = tier.trim().to_ascii_uppercase();
        p.tier_since = since;
        p.updated_at = Utc::now();
        Ok(true)
    }

    async fn graduate_expired_newcomers(&self, cutoff: DateTime<Utc>) -> Result<usize> {
        // 与 PG 的两条独立 UPDATE 对齐：tg_peers 与 admission_reviews 各自按
        // `tier = 'F' AND tier_since <= cutoff` 升级，互不关联。
        // 返回值只数 tg_peers（PG 侧 `Ok(res.rows_affected())`）。
        let mut n = 0usize;
        for mut e in self.peers.iter_mut() {
            let p = e.value_mut();
            if p.tier.eq_ignore_ascii_case("F") && p.tier_since.is_some_and(|t| t <= cutoff) {
                p.tier = "E".to_string();
                p.tier_since = Some(Utc::now());
                p.updated_at = Utc::now();
                n += 1;
            }
        }
        {
            let mut reviews = self.admission_reviews.write();
            for review in reviews.iter_mut() {
                if review.tier.eq_ignore_ascii_case("F")
                    && review.tier_since.is_some_and(|t| t <= cutoff)
                {
                    review.tier = "E".to_string();
                    review.tier_since = Some(Utc::now());
                    review.updated_at = Some(Utc::now());
                }
            }
        }
        Ok(n)
    }

    async fn set_peer_nsfw(&self, peer_id: i64, is_nsfw: bool) -> Result<bool> {
        let Some(mut p) = self.peers.get_mut(&peer_id) else {
            return Ok(false);
        };
        p.is_nsfw = is_nsfw;
        Ok(true)
    }

    async fn set_peer_category(&self, peer_id: i64, category_id: Option<i64>) -> Result<bool> {
        if !self.peers.contains_key(&peer_id) {
            return Ok(false);
        }
        self.peer_categories.insert(peer_id, category_id);
        Ok(true)
    }

    async fn set_peer_type(&self, peer_id: i64, peer_type: &str) -> Result<bool> {
        let Some(mut p) = self.peers.get_mut(&peer_id) else {
            return Ok(false);
        };
        p.peer_type = peer_type.to_string();
        Ok(true)
    }

    async fn set_peer_hot_category(&self, peer_id: i64, category_id: Option<i64>) -> Result<bool> {
        if !self.peers.contains_key(&peer_id) {
            return Ok(false);
        }
        self.peer_hot_categories.insert(peer_id, category_id);
        Ok(true)
    }

    async fn find_peer_by_username(&self, username: &str) -> Result<Option<TgPeer>> {
        let uname = username.trim_start_matches('@').to_ascii_lowercase();
        Ok(self
            .peers
            .iter()
            .find(|p| p.username.as_deref().map(|u| u.to_ascii_lowercase()) == Some(uname.clone()))
            .map(|p| p.clone()))
    }

    async fn peer_content_stats(&self) -> Result<HashMap<i64, ContentStats>> {
        let mut out: HashMap<i64, (ContentStats, f64, f64)> = HashMap::new();
        for e in self.docs.iter() {
            let d = e.value();
            let (s, views, mature_views) = out.entry(d.peer_id).or_insert_with(|| (ContentStats::default(), 0.0, 0.0));
            s.impressions += d.impressions;
            s.clicks += d.clicks;
            if matches!(d.doc_kind, DocKind::Channel | DocKind::Group) {
                continue;
            }
            s.posts += 1;
            if d.body.chars().count() >= 30 || matches!(d.doc_kind, DocKind::Video | DocKind::Photo | DocKind::File | DocKind::Audio | DocKind::Article) {
                s.substantive += 1;
            }
            s.last_post = s.last_post.max(Some(d.published_at));
            *views += d.views.max(0) as f64;
            if d.indexed_at - d.published_at >= chrono::Duration::hours(24) {
                s.mature_posts += 1;
                *mature_views += d.views.max(0) as f64;
            }
        }
        Ok(out
            .into_iter()
            .map(|(id, (mut s, views, mature_views))| {
                s.avg_post_views = views / s.posts.max(1) as f64;
                s.mature_avg_views = mature_views / s.mature_posts.max(1) as f64;
                (id, s)
            })
            .collect())
    }

    async fn peer_document_stats(
        &self,
        peer_ids: Option<&[i64]>,
    ) -> Result<HashMap<i64, PeerDocumentStats>> {
        if peer_ids.is_some_and(|ids| ids.is_empty()) {
            return Ok(HashMap::new());
        }
        let wanted: Option<HashSet<i64>> = peer_ids.map(|ids| ids.iter().copied().collect());
        let mut out: HashMap<i64, PeerDocumentStats> = HashMap::new();
        for entry in self.docs.iter() {
            let d = entry.value();
            if wanted.as_ref().is_some_and(|set| !set.contains(&d.peer_id)) {
                continue;
            }
            let stats = out.entry(d.peer_id).or_default();
            if d.status == PEER_STATUS_INDEXED {
                stats.indexed_docs += 1;
                if !matches!(d.doc_kind, DocKind::Channel | DocKind::Group) {
                    let newer = match stats.latest_post_at {
                        None => true,
                        Some(prev) => {
                            d.published_at > prev
                                || (d.published_at == prev
                                    && d.message_id.unwrap_or(i64::MIN)
                                        > stats.latest_message_id.unwrap_or(i64::MIN))
                        }
                    };
                    if newer {
                        stats.latest_post_at = Some(d.published_at);
                        stats.latest_message_id = d.message_id;
                    }
                }
            } else {
                stats.hidden_docs += 1;
            }
        }
        Ok(out)
    }

    async fn peer_first_indexed(&self, peer_ids: &[i64]) -> Result<HashMap<i64, DateTime<Utc>>> {
        let wanted: std::collections::HashSet<i64> = peer_ids.iter().copied().collect();
        let mut out: HashMap<i64, DateTime<Utc>> = HashMap::new();
        for e in self.docs.iter() {
            let d = e.value();
            if !wanted.contains(&d.peer_id) {
                continue;
            }
            out.entry(d.peer_id)
                .and_modify(|cur| {
                    if d.indexed_at < *cur {
                        *cur = d.indexed_at;
                    }
                })
                .or_insert(d.indexed_at);
        }
        Ok(out)
    }
    async fn update_peer_quality(&self, updates: &[(i64, f64)]) -> Result<()> {
        for (id, q) in updates {
            if let Some(mut p) = self.peers.get_mut(id) {
                p.quality_score = *q;
            }
        }
        Ok(())
    }

    async fn list_documents_by_simhash(&self, simhash: u64) -> Result<Vec<IndexedDocument>> {
        Ok(self
            .docs
            .iter()
            .filter(|e| e.simhash == simhash && !matches!(e.doc_kind, DocKind::Channel | DocKind::Group))
            .map(|e| e.value().clone())
            .collect())
    }

    async fn cross_posted_simhashes(&self, min_peers: usize) -> Result<Vec<u64>> {
        let mut peers: HashMap<u64, std::collections::HashSet<i64>> = HashMap::new();
        for e in self.docs.iter() {
            if e.simhash != 0 && !matches!(e.doc_kind, DocKind::Channel | DocKind::Group) {
                peers.entry(e.simhash).or_default().insert(e.peer_id);
            }
        }
        Ok(peers.into_iter().filter(|(_, p)| p.len() >= min_peers).map(|(h, _)| h).collect())
    }

    async fn find_peers_by_title(&self, title: &str) -> Result<Vec<TgPeer>> {
        Ok(self.peers.iter().filter(|p| p.title == title).take(20).map(|p| p.clone()).collect())
    }

    async fn record_peer_review(&self, r: &PeerReview) -> Result<()> {
        let mut r = r.clone();
        r.reviewed_at = Utc::now();
        self.peer_reviews.insert(r.peer_id, r);
        Ok(())
    }

    async fn get_peer_review(&self, peer_id: i64) -> Result<Option<PeerReview>> {
        Ok(self.peer_reviews.get(&peer_id).map(|r| r.clone()))
    }

    async fn list_peer_document_ids(&self, peer_id: i64) -> Result<Vec<String>> {
        Ok(self
            .docs
            .iter()
            .filter(|d| d.peer_id == peer_id)
            .map(|d| d.doc_id.clone())
            .collect())
    }

    async fn delete_documents(&self, doc_ids: &[String]) -> Result<usize> {
        Ok(doc_ids.iter().filter(|id| self.docs.remove(*id).is_some()).count())
    }

    async fn search_peers_admin(
        &self,
        query: Option<&str>,
        status: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<PeerAdminView>> {
        let q = query
            .map(|q| q.trim().trim_start_matches('@').to_lowercase())
            .filter(|q| !q.is_empty());
        let mut peers: Vec<TgPeer> = self
            .peers
            .iter()
            .filter(|p| status.map(|s| p.status == s).unwrap_or(true))
            .filter(|p| match &q {
                None => true,
                Some(q) => {
                    p.title.to_lowercase().contains(q.as_str())
                        || p.username.as_deref().map(|u| u.to_lowercase().contains(q.as_str())).unwrap_or(false)
                        || p.id.to_string() == *q
                }
            })
            .map(|p| p.clone())
            .collect();
        peers.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        Ok(peers
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|peer| {
                let doc_count = self.docs.iter().filter(|d| d.peer_id == peer.id).count() as i64;
                let category_id = self.peer_categories.get(&peer.id).and_then(|v| *v);
                let hot_category_id = self.peer_hot_categories.get(&peer.id).and_then(|v| *v);
                let review = self.peer_reviews.get(&peer.id).map(|r| r.clone());
                PeerAdminView { peer, doc_count,
                    category_id,
                    hot_category_id, review }
            })
            .collect())
    }

    async fn upsert_shared_index_catalog(&self, node_id: &str, catalog: &IndexCatalog) -> Result<()> {
        self.shared_index_catalogs
            .write()
            .insert((node_id.to_string(), catalog.index_name.clone()), catalog.clone());
        Ok(())
    }

    async fn list_shared_index_splits(&self, index_name: &str) -> Result<Vec<IndexSplit>> {
        let mut out: Vec<IndexSplit> = Vec::new();
        for ((_, name), catalog) in self.shared_index_catalogs.read().iter() {
            if name != index_name {
                continue;
            }
            for split in catalog
                .active_splits
                .iter()
                .chain(catalog.active_split.iter())
            {
                if split.state.eq_ignore_ascii_case("published")
                    && !out
                        .iter()
                        .any(|s| s.split_id == split.split_id && s.node_id == split.node_id)
                {
                    out.push(split.clone());
                }
            }
        }
        out.sort_by(|a, b| a.node_id.cmp(&b.node_id).then(a.split_id.cmp(&b.split_id)));
        Ok(out)
    }

    async fn get_shared_index_catalog(
        &self,
        node_id: &str,
        index_name: &str,
    ) -> Result<Option<IndexCatalog>> {
        Ok(self
            .shared_index_catalogs
            .read()
            .get(&(node_id.to_string(), index_name.to_string()))
            .cloned())
    }

    async fn get_setting(&self, key: &str) -> Result<Option<serde_json::Value>> {
        Ok(self.settings.get(key).map(|v| v.clone()))
    }

    async fn upsert_bot_instance(&self, instance: &BotInstance) -> Result<BotInstance> {
        let mut rows = self.bot_instances.write();
        let now = Utc::now();
        if let Some(existing) = rows.iter_mut().find(|r| r.bot_username == instance.bot_username) {
            let created_at = existing.created_at;
            let total_queries = existing.total_queries;
            let mut next = instance.clone();
            next.created_at = created_at;
            next.total_queries = total_queries;
            next.updated_at = now;
            *existing = next.clone();
            return Ok(next);
        }
        let mut next = instance.clone();
        if next.created_at.timestamp() == 0 {
            next.created_at = now;
        }
        next.updated_at = now;
        rows.push(next.clone());
        Ok(next)
    }

    async fn get_bot_instance(&self, bot_username: &str) -> Result<Option<BotInstance>> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        Ok(self
            .bot_instances
            .read()
            .iter()
            .find(|r| r.bot_username.to_ascii_lowercase() == key)
            .cloned())
    }

    async fn get_bot_instance_by_bot_id(&self, bot_id: i64) -> Result<Option<BotInstance>> {
        Ok(self
            .bot_instances
            .read()
            .iter()
            .find(|r| r.bot_id == Some(bot_id))
            .cloned())
    }

    async fn list_bot_instances(&self) -> Result<Vec<BotInstance>> {
        let mut rows = self.bot_instances.read().clone();
        rows.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(a.bot_username.cmp(&b.bot_username)));
        Ok(rows)
    }

    async fn delete_bot_instance(&self, bot_username: &str) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let mut rows = self.bot_instances.write();
        let before = rows.len();
        rows.retain(|r| r.bot_username.to_ascii_lowercase() != key);
        // 0066：实例没了，它的 `bot_menu_bindings` 行也一起清（PG 侧同语义）。
        let deleted = rows.len() != before;
        drop(rows);
        self.bot_menu_bindings.write().remove(&key);
        Ok(deleted)
    }

    async fn set_bot_instance_active(&self, bot_username: &str, active: bool) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let mut rows = self.bot_instances.write();
        let Some(row) = rows.iter_mut().find(|r| r.bot_username.to_ascii_lowercase() == key) else {
            return Ok(false);
        };
        row.is_active = active;
        row.updated_at = Utc::now();
        Ok(true)
    }

    async fn set_bot_instance_profile_state(
        &self,
        bot_username: &str,
        aligned: bool,
        drift: &[String],
        revenue_enabled: bool,
    ) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let mut rows = self.bot_instances.write();
        let Some(row) = rows.iter_mut().find(|r| r.bot_username.to_ascii_lowercase() == key) else {
            return Ok(false);
        };
        let now = Utc::now();
        row.profile_aligned = aligned;
        row.profile_drift = drift.to_vec();
        row.revenue_enabled = revenue_enabled;
        row.last_profile_check_at = Some(now);
        row.updated_at = now;
        Ok(true)
    }

    async fn bot_active_user_counts(&self, days: i32) -> Result<HashMap<String, i64>> {
        let since = Utc::now() - chrono::Duration::days(days.max(1) as i64);
        let mut sets: HashMap<String, HashSet<i64>> = HashMap::new();
        for task in self.search_tasks.read().iter() {
            let bot = task.bot_username.trim();
            if bot.is_empty() {
                continue;
            }
            let Some(uid) = task.tg_user_id else {
                continue;
            };
            let at = task.created_at.or(task.updated_at);
            if at.is_some_and(|t| t < since) {
                continue;
            }
            sets.entry(bot.to_ascii_lowercase()).or_default().insert(uid);
        }
        Ok(sets.into_iter().map(|(k, v)| (k, v.len() as i64)).collect())
    }

    async fn bot_last_activity_times(&self) -> Result<HashMap<String, DateTime<Utc>>> {
        let mut out: HashMap<String, DateTime<Utc>> = HashMap::new();
        for task in self.search_tasks.read().iter() {
            let bot = task.bot_username.trim();
            if bot.is_empty() {
                continue;
            }
            let Some(at) = task.created_at.or(task.updated_at) else {
                continue;
            };
            let key = bot.to_ascii_lowercase();
            let replace = out.get(&key).is_none_or(|cur| at > *cur);
            if replace {
                out.insert(key, at);
            }
        }
        Ok(out)
    }

    async fn bot_daily_growth(&self, bot_username: &str, days: i32) -> Result<Vec<BotDailyGrowth>> {
        let bot = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let days = days.clamp(1, 90);
        let today = beijing_day(Utc::now());
        let mut out: Vec<BotDailyGrowth> = (0..days)
            .rev()
            .map(|i| BotDailyGrowth {
                day: (today - chrono::Duration::days(i as i64)).format("%Y-%m-%d").to_string(),
                ..Default::default()
            })
            .collect();
        let index: HashMap<String, usize> = out
            .iter()
            .enumerate()
            .map(|(i, g)| (g.day.clone(), i))
            .collect();
        let mut users_by_day: HashMap<String, HashSet<i64>> = HashMap::new();
        for task in self.search_tasks.read().iter() {
            if task.bot_username.trim().trim_start_matches('@').to_ascii_lowercase() != bot {
                continue;
            }
            let Some(at) = task.created_at.or(task.updated_at) else { continue };
            let day = beijing_day(at).format("%Y-%m-%d").to_string();
            let Some(&i) = index.get(&day) else { continue };
            out[i].search_tasks += 1;
            if let Some(uid) = task.tg_user_id {
                users_by_day.entry(day).or_default().insert(uid);
            }
        }
        for (day, users) in users_by_day {
            if let Some(&i) = index.get(&day) {
                out[i].active_users = users.len() as i64;
            }
        }
        for event in self.traffic_events.read().iter() {
            if event.bot_username.trim().trim_start_matches('@').to_ascii_lowercase() != bot {
                continue;
            }
            let Some(at) = event.occurred_at.or(event.received_at) else { continue };
            let day = beijing_day(at).format("%Y-%m-%d").to_string();
            let Some(&i) = index.get(&day) else { continue };
            match event.event_type.as_str() {
                // 每日增长只展示原始事件计数，不计算 CTR；点击类事件合并展示为 click + ad_click。
                TRAFFIC_EVENT_IMPRESSION => out[i].impressions += 1,
                TRAFFIC_EVENT_CLICK | TRAFFIC_EVENT_AD_CLICK => out[i].clicks += 1,
                _ => {}
            }
        }
        Ok(out)
    }

    async fn list_digest_subscribers(&self) -> Result<Vec<i64>> {
        let mut out: Vec<i64> = self
            .user_preferences
            .iter()
            .filter(|p| p.value().digest_subscribed)
            .map(|p| *p.key())
            .collect();
        out.sort_unstable();
        Ok(out)
    }

    async fn list_recent_search_tasks(&self, limit: usize) -> Result<Vec<SearchTask>> {
        let mut rows: Vec<SearchTask> = self.search_tasks.read().iter().cloned().collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit.clamp(1, 100_000));
        Ok(rows)
    }

    async fn list_traffic_events_since(&self, since: DateTime<Utc>, limit: usize) -> Result<Vec<TrafficEvent>> {
        let mut rows: Vec<TrafficEvent> = self
            .traffic_events
            .read()
            .iter()
            .filter(|e| e.occurred_at.or(e.received_at).is_some_and(|t| t >= since))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        rows.truncate(limit.clamp(1, 100_000));
        Ok(rows)
    }

    async fn touch_bot_instance_last_seen(&self, bot_username: &str) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let mut rows = self.bot_instances.write();
        let Some(row) = rows.iter_mut().find(|r| r.bot_username.to_ascii_lowercase() == key) else {
            return Ok(false);
        };
        row.last_seen_at = Some(Utc::now());
        Ok(true)
    }

    async fn put_setting(&self, key: &str, value: &serde_json::Value) -> Result<()> {
        self.settings.insert(key.to_string(), value.clone());
        Ok(())
    }

    async fn list_categories(&self, vertical: Option<&str>) -> Result<Vec<Category>> {
        let mut rows: Vec<Category> = self
            .categories
            .read()
            .iter()
            .filter(|c| vertical.is_none_or(|v| c.vertical == v))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.id.cmp(&b.id)));
        Ok(rows)
    }

    async fn list_hot_categories(&self) -> Result<Vec<HotCategory>> {
        let mut rows = self.hot_categories.read().clone();
        rows.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.id.cmp(&b.id)));
        Ok(rows)
    }

    async fn upsert_hot_category(&self, category: &HotCategory) -> Result<HotCategory> {
        let mut rows = self.hot_categories.write();
        if let Some(existing) = rows.iter_mut().find(|c| c.slug == category.slug) {
            existing.emoji = category.emoji.clone();
            existing.name = category.name.clone();
            existing.keywords = category.keywords.clone();
            existing.sort = category.sort;
            existing.enabled = category.enabled;
            return Ok(existing.clone());
        }
        let row = HotCategory {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            slug: category.slug.clone(),
            emoji: category.emoji.clone(),
            name: category.name.clone(),
            keywords: category.keywords.clone(),
            sort: category.sort,
            enabled: category.enabled,
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn reorder_hot_categories(&self, slugs: &[String]) -> Result<usize> {
        // 先在副本上算完新 sort，再整体替换：与 PG 的事务语义一致（不留半改状态）。
        let mut rows = self.hot_categories.write();
        let mut next: Vec<HotCategory> = rows.clone();
        let mut updated = 0usize;
        for (i, slug) in slugs.iter().enumerate() {
            if let Some(row) = next.iter_mut().find(|c| &c.slug == slug) {
                row.sort = ((i + 1) * 10) as i32;
                updated += 1;
            }
        }
        *rows = next;
        Ok(updated)
    }

    async fn delete_hot_category(&self, slug: &str) -> Result<bool> {
        let mut rows = self.hot_categories.write();
        let Some(id) = rows.iter().find(|c| c.slug == slug).map(|c| c.id) else {
            return Ok(false);
        };
        rows.retain(|c| c.slug != slug);
        let mut meta = self.hot_keyword_meta.write();
        for m in meta.values_mut() {
            if m.category_id == Some(id) {
                m.category_id = None;
            }
        }
        Ok(true)
    }

    async fn list_hot_keyword_meta(&self, limit: usize) -> Result<Vec<HotKeywordMeta>> {
        let mut rows: Vec<HotKeywordMeta> =
            self.hot_keyword_meta.read().values().cloned().collect();
        rows.sort_by(|a, b| {
            let ka = if a.sort > 0 { a.sort } else { i32::MAX };
            let kb = if b.sort > 0 { b.sort } else { i32::MAX };
            ka.cmp(&kb).then(a.keyword.cmp(&b.keyword))
        });
        rows.truncate(limit);
        Ok(rows)
    }

    async fn reorder_hot_keywords(&self, keywords: &[String]) -> Result<usize> {
        // 先在副本上算完新 sort，再整体替换：与 PG 的事务语义一致（不留半改状态）。
        let mut rows = self.hot_keyword_meta.write();
        let mut next: HashMap<String, HotKeywordMeta> = rows.clone();
        let mut updated = 0usize;
        for (i, kw) in keywords.iter().enumerate() {
            let key = kw.to_lowercase();
            if let Some(row) = next.get_mut(&key) {
                row.sort = ((i + 1) * 10) as i32;
                updated += 1;
            }
        }
        *rows = next;
        Ok(updated)
    }

    async fn upsert_hot_keyword_meta(&self, meta: &HotKeywordMeta) -> Result<HotKeywordMeta> {
        let key = meta.keyword.to_lowercase();
        let mut row = meta.clone();
        row.keyword = key.clone();
        self.hot_keyword_meta.write().insert(key, row.clone());
        Ok(row)
    }

    async fn upsert_category(&self, category: &Category) -> Result<Category> {
        let vertical = if category.vertical.is_empty() { "generic".to_string() } else { category.vertical.clone() };
        let mut rows = self.categories.write();
        if let Some(existing) = rows.iter_mut().find(|c| c.slug == category.slug) {
            existing.name = category.name.clone();
            existing.parent_id = category.parent_id;
            existing.vertical = vertical;
            existing.sort = category.sort;
            existing.enabled = category.enabled;
            return Ok(existing.clone());
        }
        let row = Category {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            slug: category.slug.clone(),
            name: category.name.clone(),
            parent_id: category.parent_id,
            vertical,
            sort: category.sort,
            enabled: category.enabled,
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn list_facets(&self, vertical: Option<&str>) -> Result<Vec<Facet>> {
        let mut rows: Vec<Facet> = self
            .facets
            .read()
            .iter()
            .filter(|f| vertical.is_none_or(|v| f.vertical == v))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.id.cmp(&b.id)));
        Ok(rows)
    }

    async fn upsert_facet(&self, facet: &Facet) -> Result<Facet> {
        let mut rows = self.facets.write();
        if let Some(existing) = rows
            .iter_mut()
            .find(|f| f.vertical == facet.vertical && f.key == facet.key && f.code == facet.code)
        {
            existing.label = facet.label.clone();
            existing.sort = facet.sort;
            existing.enabled = facet.enabled;
            return Ok(existing.clone());
        }
        let row = Facet { id: self.next_id.fetch_add(1, Ordering::Relaxed), ..facet.clone() };
        rows.push(row.clone());
        Ok(row)
    }

    async fn list_quick_filters(&self, vertical: Option<&str>) -> Result<Vec<QuickFilter>> {
        let mut rows: Vec<QuickFilter> = self
            .quick_filters
            .read()
            .iter()
            .filter(|f| vertical.is_none_or(|v| f.vertical == v))
            .cloned()
            .collect();
        rows.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.id.cmp(&b.id)));
        Ok(rows)
    }

    async fn upsert_quick_filter(&self, filter: &QuickFilter) -> Result<QuickFilter> {
        let mut rows = self.quick_filters.write();
        if let Some(existing) = rows
            .iter_mut()
            .find(|f| f.vertical == filter.vertical && f.facet_key == filter.facet_key && f.code == filter.code)
        {
            existing.label = filter.label.clone();
            existing.sort = filter.sort;
            existing.enabled = filter.enabled;
            return Ok(existing.clone());
        }
        let row = QuickFilter { id: self.next_id.fetch_add(1, Ordering::Relaxed), ..filter.clone() };
        rows.push(row.clone());
        Ok(row)
    }

    async fn find_keyword(&self, title: &str) -> Result<Option<Keyword>> {
        let needle = title.trim().to_lowercase();
        Ok(self
            .keywords
            .read()
            .iter()
            .find(|k| k.title.trim().to_lowercase() == needle)
            .cloned())
    }

    async fn upsert_keyword(&self, title: &str, money_cents: i64, enabled: bool) -> Result<Keyword> {
        let title = title.trim();
        let mut rows = self.keywords.write();
        if let Some(existing) = rows.iter_mut().find(|k| k.title.eq_ignore_ascii_case(title)) {
            existing.money_cents = money_cents;
            existing.enabled = enabled;
            return Ok(existing.clone());
        }
        let row = Keyword {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            title: title.to_string(),
            money_cents,
            sea: 0,
            enabled,
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn list_keywords(&self, limit: usize) -> Result<Vec<Keyword>> {
        let mut rows: Vec<Keyword> = self.keywords.read().clone();
        rows.sort_by(|a, b| b.sea.cmp(&a.sea).then(a.id.cmp(&b.id)));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn bump_keyword_search(&self, title: &str) -> Result<()> {
        let needle = title.trim().to_lowercase();
        if let Some(k) = self
            .keywords
            .write()
            .iter_mut()
            .find(|k| k.title.trim().to_lowercase() == needle)
        {
            k.sea += 1;
        }
        Ok(())
    }

    async fn list_keyword_targets(&self, keyword_title: &str) -> Result<Vec<KeywordTarget>> {
        let needle = keyword_title.trim().to_lowercase();
        let Some(kw) = self
            .keywords
            .read()
            .iter()
            .find(|k| k.title.trim().to_lowercase() == needle)
            .cloned()
        else {
            return Ok(Vec::new());
        };
        let now = Utc::now();
        let mut rows: Vec<KeywordTarget> = self
            .keyword_targets
            .read()
            .iter()
            .filter(|t| t.keyword_id == kw.id)
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            let pa = a.paid_until.is_some_and(|u| u > now);
            let pb = b.paid_until.is_some_and(|u| u > now);
            pb.cmp(&pa).then(b.sort.cmp(&a.sort)).then(a.id.cmp(&b.id))
        });
        Ok(rows)
    }

    async fn upsert_keyword_target(
        &self,
        keyword_id: i64,
        peer_id: i64,
        sort: i32,
        paid_until: Option<chrono::DateTime<Utc>>,
    ) -> Result<KeywordTarget> {
        let mut rows = self.keyword_targets.write();
        if let Some(existing) = rows.iter_mut().find(|t| t.keyword_id == keyword_id && t.peer_id == peer_id) {
            existing.sort = sort;
            existing.paid_until = paid_until;
            return Ok(existing.clone());
        }
        let row = KeywordTarget {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            keyword_id,
            peer_id,
            sort,
            paid_until,
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn delete_keyword_target(&self, id: i64) -> Result<bool> {
        let mut rows = self.keyword_targets.write();
        let before = rows.len();
        rows.retain(|t| t.id != id);
        Ok(rows.len() != before)
    }

    async fn record_discovery_link(&self, link: &DiscoveryLink) -> Result<bool> {
        let mut rows = self.discovery_links.write();
        if let Some(existing) = rows.iter_mut().find(|l| {
            let same_username = if link.username.starts_with('+') {
                // 邀请 hash 区分大小写（与 PG 唯一键语义一致）。
                l.username == link.username
            } else {
                l.username.eq_ignore_ascii_case(&link.username)
            };
            l.keyword == link.keyword && l.source == link.source && same_username
        }) {
            existing.title = link.title.clone();
            existing.provider = link.provider.clone();
            existing.member_count = link.member_count;
            existing.kind = link.kind.clone();
            existing.discovered_at = Some(Utc::now());
            return Ok(false);
        }
        let mut row = link.clone();
        row.id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if row.harvest_state.is_empty() {
            row.harvest_state = "pending".to_string();
        }
        row.discovered_at = Some(Utc::now());
        rows.push(row);
        Ok(true)
    }

    async fn list_discovery_links(&self, state: Option<&str>, limit: usize) -> Result<Vec<DiscoveryLink>> {
        let mut rows: Vec<DiscoveryLink> = self
            .discovery_links
            .read()
            .iter()
            .filter(|l| state.is_none_or(|s| l.harvest_state == s))
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn queue_pending_discovery_links(&self, limit: usize) -> Result<Vec<DiscoveryLink>> {
        let mut rows = self.discovery_links.write();
        let mut out = Vec::new();
        for link in rows.iter_mut() {
            if link.harvest_state == "pending" && out.len() < limit {
                link.harvest_state = "queued".to_string();
                out.push(link.clone());
            }
        }
        Ok(out)
    }

    async fn upsert_collector_node(&self, node_id: &str, capabilities: &[String]) -> Result<CollectorNode> {
        let mut rows = self.collector_nodes.write();
        let now = Utc::now();
        if let Some(existing) = rows.iter_mut().find(|n| n.node_id == node_id) {
            existing.capabilities = capabilities.to_vec();
            existing.last_heartbeat = Some(now);
            return Ok(existing.clone());
        }
        let node = CollectorNode {
            node_id: node_id.to_string(),
            capabilities: capabilities.to_vec(),
            last_heartbeat: Some(now),
        };
        rows.push(node.clone());
        Ok(node)
    }

    async fn list_collector_nodes(&self, limit: usize) -> Result<Vec<CollectorNode>> {
        let mut rows: Vec<CollectorNode> = self.collector_nodes.read().clone();
        rows.sort_by(|a, b| b.last_heartbeat.cmp(&a.last_heartbeat));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn claim_crawl_task_for_node(&self, node_id: &str, lease_secs: i64) -> Result<Option<(TaskLease, CrawlTask)>> {
        let now = Utc::now();
        let lease_until = now + Duration::seconds(lease_secs.max(1));
        let mut q = self.crawl_queue.write();
        let idx = q.iter().position(|r| {
            r.state == "queued"
                || (r.state == "processing" && r.lease_until.is_some_and(|t| t < now))
        });
        if let Some(i) = idx {
            let row = &mut q[i];
            row.state = "processing".to_string();
            row.owner_node = Some(node_id.to_string());
            row.lease_until = Some(lease_until);
            row.attempts += 1;
            self.crawl_finished_at
                .insert(crawl_target_key(&row.task.target), now);
            let lease = TaskLease {
                task_id: row.id,
                owner_node: node_id.to_string(),
                lease_until: Some(lease_until),
                attempts: row.attempts as u32,
            };
            return Ok(Some((lease, row.task.clone())));
        }
        Ok(None)
    }

    async fn renew_crawl_task_lease(&self, lease: &TaskLease, lease_secs: i64) -> Result<bool> {
        let now = Utc::now();
        let mut q = self.crawl_queue.write();
        let Some(row) = q.iter_mut().find(|r| r.id == lease.task_id) else {
            return Ok(false);
        };
        if row.state != "processing" || row.owner_node.as_deref() != Some(lease.owner_node.as_str()) {
            return Ok(false);
        }
        if row.lease_until.is_some_and(|t| t < now) {
            return Ok(false);
        }
        row.lease_until = Some(now + Duration::seconds(lease_secs.max(1)));
        Ok(true)
    }

    async fn complete_crawl_task_leased(&self, lease: &TaskLease, state: &str, _reason: Option<&str>) -> Result<bool> {
        let now = Utc::now();
        let mut q = self.crawl_queue.write();
        let Some(row) = q.iter_mut().find(|r| r.id == lease.task_id) else {
            return Ok(false);
        };
        // 租约围栏：只有当前持有未过期租约的节点可回写结果；过期/被接管的旧节点结果作废。
        if row.state != "processing" || row.owner_node.as_deref() != Some(lease.owner_node.as_str()) {
            return Ok(false);
        }
        if row.lease_until.is_some_and(|t| t < now) {
            return Ok(false);
        }
        row.state = state.to_string();
        row.owner_node = None;
        row.lease_until = None;
        self.crawl_finished_at
            .insert(crawl_target_key(&row.task.target), now);
        Ok(true)
    }

    // --- Menu = brand (2026-12-27): menus / menu_revisions / bot_menu_bindings ---

    async fn list_menus(&self) -> Result<Vec<Menu>> {
        let mut out = self.menus.read().clone();
        out.sort_by_key(|m| m.id);
        Ok(out)
    }

    async fn get_menu(&self, menu_id: i64) -> Result<Option<Menu>> {
        Ok(self.menus.read().iter().find(|m| m.id == menu_id).cloned())
    }

    async fn create_menu(
        &self,
        brand_name: &str,
        official_channel: &str,
        menu_button: &str,
        updated_by: Option<i64>,
    ) -> Result<Menu> {
        let brand_name = brand_name.trim();
        let now = Utc::now();
        let mut rows = self.menus.write();
        if rows.iter().any(|m| m.brand_name.trim() == brand_name) {
            return Err(SousouError::Storage(DUPLICATE_BRAND_NAME.to_string()));
        }
        let menu = Menu {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            brand_name: brand_name.to_string(),
            official_channel: official_channel.trim().to_string(),
            menu_button: menu_button.trim().to_string(),
            draft_doc: serde_json::json!({}),
            published_revision_id: None,
            published_revision_no: None,
            published_doc: None,
            created_at: now,
            updated_by,
            updated_at: now,
        };
        rows.push(menu.clone());
        Ok(menu)
    }

    async fn update_menu_brand(
        &self,
        menu_id: i64,
        brand_name: &str,
        official_channel: &str,
        menu_button: &str,
        updated_by: Option<i64>,
    ) -> Result<Menu> {
        let brand_name = brand_name.trim();
        let now = Utc::now();
        let mut rows = self.menus.write();
        let Some(idx) = rows.iter().position(|m| m.id == menu_id) else {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        };
        if rows
            .iter()
            .any(|m| m.id != menu_id && m.brand_name.trim() == brand_name)
        {
            return Err(SousouError::Storage(DUPLICATE_BRAND_NAME.to_string()));
        }
        let row = &mut rows[idx];
        row.brand_name = brand_name.to_string();
        row.official_channel = official_channel.trim().to_string();
        row.menu_button = menu_button.trim().to_string();
        row.updated_by = updated_by;
        row.updated_at = now;
        Ok(row.clone())
    }

    async fn save_menu_draft(
        &self,
        menu_id: i64,
        draft_doc: &serde_json::Value,
        updated_by: Option<i64>,
    ) -> Result<Menu> {
        let now = Utc::now();
        let mut rows = self.menus.write();
        let Some(row) = rows.iter_mut().find(|m| m.id == menu_id) else {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        };
        row.draft_doc = draft_doc.clone();
        row.updated_by = updated_by;
        row.updated_at = now;
        Ok(row.clone())
    }

    async fn publish_menu(
        &self,
        menu_id: i64,
        doc: &serde_json::Value,
        by: Option<i64>,
        note: &str,
    ) -> Result<MenuRevision> {
        let now = Utc::now();
        let mut revisions = self.menu_revisions.write();
        let version_no = revisions
            .iter()
            .filter(|r| r.menu_id == menu_id)
            .map(|r| r.version_no)
            .max()
            .unwrap_or(0)
            + 1;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let rev = MenuRevision {
            id,
            menu_id,
            version_no,
            doc: doc.clone(),
            created_at: now,
            updated_at: now,
            published_at: Some(now),
            published_by: by,
            note: note.trim().to_string(),
        };
        revisions.push(rev.clone());
        drop(revisions);
        let mut rows = self.menus.write();
        let Some(row) = rows.iter_mut().find(|m| m.id == menu_id) else {
            // 菜单不存在：撤掉刚追加的版本，返回 NotFound（与 save_menu_draft 一致）。
            self.menu_revisions.write().retain(|r| r.id != rev.id);
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        };
        row.draft_doc = doc.clone();
        row.published_revision_id = Some(rev.id);
        row.published_revision_no = Some(rev.version_no);
        row.published_doc = Some(doc.clone());
        row.updated_by = by;
        row.updated_at = now;
        Ok(rev)
    }

    async fn list_menu_revisions(&self, menu_id: i64) -> Result<Vec<MenuRevision>> {
        let mut out: Vec<MenuRevision> = self
            .menu_revisions
            .read()
            .iter()
            .filter(|r| r.menu_id == menu_id)
            .cloned()
            .collect();
        out.sort_by(|a, b| b.version_no.cmp(&a.version_no));
        Ok(out)
    }

    async fn rollback_menu(
        &self,
        menu_id: i64,
        version_no: i32,
        by: Option<i64>,
        note: &str,
    ) -> Result<MenuRevision> {
        let doc = {
            let revisions = self.menu_revisions.read();
            revisions
                .iter()
                .find(|r| r.menu_id == menu_id && r.version_no == version_no)
                .map(|r| r.doc.clone())
        }
        .ok_or_else(|| SousouError::NotFound(format!("menu revision {version_no} for menu {menu_id}")))?;
        let note = if note.trim().is_empty() {
            format!("回滚到 v{version_no}")
        } else {
            note.trim().to_string()
        };
        self.publish_menu(menu_id, &doc, by, &note).await
    }

    async fn get_bot_menu_binding(&self, bot_username: &str) -> Result<Option<i64>> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        Ok(self.bot_menu_bindings.read().get(&key).copied())
    }

    async fn set_bot_menu_binding(
        &self,
        bot_username: &str,
        menu_id: Option<i64>,
    ) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let Some(menu_id) = menu_id else {
            self.bot_menu_bindings.write().remove(&key);
            return Ok(true);
        };
        if !self.menus.read().iter().any(|m| m.id == menu_id) {
            return Err(SousouError::NotFound(format!("menu {menu_id}")));
        }
        self.bot_menu_bindings.write().insert(key, menu_id);
        Ok(true)
    }

    async fn list_bot_menu_bindings(&self) -> Result<Vec<(String, i64)>> {
        let mut out: Vec<(String, i64)> = self
            .bot_menu_bindings
            .read()
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    async fn set_bot_parent(
        &self,
        bot_username: &str,
        parent_bot_username: Option<&str>,
    ) -> Result<bool> {
        let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
        let parent = parent_bot_username
            .map(|p| p.trim().trim_start_matches('@').to_ascii_lowercase())
            .filter(|p| !p.is_empty());
        let mut rows = self.bot_instances.write();
        let Some(row) = rows
            .iter_mut()
            .find(|i| i.bot_username.eq_ignore_ascii_case(&key))
        else {
            return Ok(false);
        };
        row.parent_bot_username = parent;
        row.updated_at = Utc::now();
        Ok(true)
    }

    async fn list_system_bots(&self) -> Result<Vec<BotInstance>> {
        let mut out: Vec<BotInstance> = self
            .bot_instances
            .read()
            .iter()
            .filter(|i| i.owner_tg_uid.is_none())
            .cloned()
            .collect();
        out.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then_with(|| a.bot_username.to_ascii_lowercase().cmp(&b.bot_username.to_ascii_lowercase()))
        });
        Ok(out)
    }

    async fn list_ranking_defs(&self) -> Result<Vec<RankingDef>> {
        let mut rows = self.ranking_defs.read().clone();
        rows.sort_by(|a, b| a.key.cmp(&b.key));
        Ok(rows)
    }

    async fn upsert_ranking_def(&self, def: &RankingDef) -> Result<RankingDef> {
        let mut rows = self.ranking_defs.write();
        if let Some(existing) = rows.iter_mut().find(|d| d.key == def.key) {
            *existing = def.clone();
            return Ok(existing.clone());
        }
        rows.push(def.clone());
        Ok(def.clone())
    }

    async fn list_ranking_entries(&self, def_key: &str) -> Result<Vec<RankingEntry>> {
        let mut rows: Vec<RankingEntry> = self
            .ranking_entries
            .read()
            .iter()
            .filter(|e| e.def_key == def_key)
            .cloned()
            .collect();
        rows.sort_by(|a, b| {
            let sa = if a.sort > 0 { a.sort as i64 } else { i64::MAX };
            let sb = if b.sort > 0 { b.sort as i64 } else { i64::MAX };
            b.pinned
                .cmp(&a.pinned)
                .then(sa.cmp(&sb))
                .then(b.score.total_cmp(&a.score))
                .then(a.id.cmp(&b.id))
        });
        Ok(rows)
    }

    async fn upsert_ranking_entry(&self, entry: &RankingEntry) -> Result<RankingEntry> {
        let mut rows = self.ranking_entries.write();
        if let Some(existing) = rows
            .iter_mut()
            .find(|e| e.def_key == entry.def_key && e.target == entry.target)
        {
            existing.title = entry.title.clone();
            existing.kind = entry.kind.clone();
            existing.sort = entry.sort;
            existing.pinned = entry.pinned;
            existing.hidden = entry.hidden;
            existing.score = entry.score;
            existing.meta = entry.meta.clone();
            return Ok(existing.clone());
        }
        let row = RankingEntry {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            def_key: entry.def_key.clone(),
            target: entry.target.clone(),
            title: entry.title.clone(),
            kind: entry.kind.clone(),
            sort: entry.sort,
            pinned: entry.pinned,
            hidden: entry.hidden,
            score: entry.score,
            meta: entry.meta.clone(),
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn reorder_ranking_entries(&self, def_key: &str, ids: &[i64]) -> Result<usize> {
        let mut rows = self.ranking_entries.write();
        let mut updated = 0usize;
        for (i, id) in ids.iter().enumerate() {
            if let Some(row) = rows.iter_mut().find(|e| e.id == *id && e.def_key == def_key) {
                row.sort = ((i + 1) * 10) as i32;
                updated += 1;
            }
        }
        Ok(updated)
    }

    async fn delete_ranking_entry(&self, id: i64) -> Result<bool> {
        let mut rows = self.ranking_entries.write();
        let before = rows.len();
        rows.retain(|e| e.id != id);
        Ok(rows.len() != before)
    }

    async fn create_search_task(&self, task: &SearchTask) -> Result<SearchTask> {
        let now = Utc::now();
        let mut row = task.clone();
        row.id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if row.status.trim().is_empty() {
            row.status = "running".to_string();
        }
        if row.filters.is_null() {
            row.filters = serde_json::json!({});
        }
        if row.expires_at.is_none() {
            row.expires_at = Some(now + Duration::hours(24));
        }
        row.created_at = Some(task.created_at.unwrap_or(now));
        row.updated_at = Some(now);
        self.search_tasks.write().push(row.clone());
        Ok(row)
    }

    async fn get_search_task(&self, id: i64) -> Result<Option<SearchTask>> {
        Ok(self
            .search_tasks
            .read()
            .iter()
            .find(|t| t.id == id)
            .cloned())
    }

    async fn get_search_task_by_token(&self, token: &str) -> Result<Option<SearchTask>> {
        let token = token.trim();
        if token.is_empty() {
            return Ok(None);
        }
        Ok(self
            .search_tasks
            .read()
            .iter()
            .rev()
            .find(|t| t.query_token == token)
            .cloned())
    }

    async fn list_search_tasks(
        &self,
        status: Option<&str>,
        entry_kind: Option<&str>,
        q: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SearchTask>> {
        let needle = q.map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
        let mut rows: Vec<SearchTask> = self
            .search_tasks
            .read()
            .iter()
            .filter(|t| status.is_none_or(|s| t.status == s))
            .filter(|t| entry_kind.is_none_or(|s| t.entry_kind == s))
            .filter(|t| {
                needle.as_ref().is_none_or(|n| {
                    t.keyword.to_lowercase().contains(n)
                        || t.user_name.to_lowercase().contains(n)
                        || t.chat_title.to_lowercase().contains(n)
                        || t.bot_username.to_lowercase().contains(n)
                })
            })
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit.max(1));
        Ok(rows)
    }

    async fn list_search_tasks_for_user(&self, tg_user_id: i64, limit: usize) -> Result<Vec<SearchTask>> {
        let mut rows: Vec<SearchTask> = self
            .search_tasks
            .read()
            .iter()
            .filter(|t| t.tg_user_id == Some(tg_user_id))
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.id.cmp(&a.id));
        rows.truncate(limit.max(1));
        Ok(rows)
    }

    async fn set_search_task_token(&self, id: i64, token: &str) -> Result<bool> {
        let mut rows = self.search_tasks.write();
        if let Some(row) = rows.iter_mut().find(|t| t.id == id) {
            row.query_token = token.to_string();
            row.updated_at = Some(Utc::now());
            return Ok(true);
        }
        Ok(false)
    }

    async fn complete_search_task(
        &self,
        id: i64,
        status: &str,
        result_count: i32,
        latency_ms: i64,
        message_id: Option<i32>,
        error: &str,
    ) -> Result<bool> {
        let now = Utc::now();
        let mut rows = self.search_tasks.write();
        let Some(row) = rows.iter_mut().find(|t| t.id == id) else {
            return Ok(false);
        };
        row.status = status.to_string();
        row.result_count = result_count;
        row.latency_ms = latency_ms;
        if message_id.is_some() {
            row.message_id = message_id;
        }
        row.error = error.to_string();
        row.updated_at = Some(now);
        if matches!(status, "done" | "failed") {
            row.finished_at = Some(now);
        }
        Ok(true)
    }

    async fn list_search_task_events(&self, task_id: i64, limit: usize) -> Result<Vec<SearchTaskEvent>> {
        let mut rows: Vec<SearchTaskEvent> = self
            .traffic_events
            .read()
            .iter()
            .filter(|e| e.search_task_id == Some(task_id))
            .map(|e| SearchTaskEvent {
                id: e.id,
                task_id,
                kind: e
                    .meta
                    .get("legacy_kind")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&e.event_type)
                    .to_string(),
                payload: e.meta.clone(),
                created_at: e.occurred_at,
            })
            .collect();
        rows.sort_by(|a, b| a.id.cmp(&b.id));
        rows.truncate(limit.max(1));
        Ok(rows)
    }

    async fn count_recent_search_tasks_by_user(
        &self,
        tg_user_id: i64,
        chat_id: Option<i64>,
        window_secs: i64,
    ) -> Result<i64> {
        let cutoff = Utc::now() - Duration::seconds(window_secs.max(1));
        Ok(self
            .search_tasks
            .read()
            .iter()
            .filter(|t| t.tg_user_id == Some(tg_user_id))
            .filter(|t| chat_id.is_none_or(|c| t.chat_id == c))
            .filter(|t| t.created_at.map(|at| at >= cutoff).unwrap_or(false))
            .count() as i64)
    }

    async fn count_recent_search_tasks_by_chat(&self, chat_id: i64, window_secs: i64) -> Result<i64> {
        let cutoff = Utc::now() - Duration::seconds(window_secs.max(1));
        Ok(self
            .search_tasks
            .read()
            .iter()
            .filter(|t| t.chat_id == chat_id)
            .filter(|t| t.created_at.map(|at| at >= cutoff).unwrap_or(false))
            .count() as i64)
    }

    async fn enqueue_bot_job(&self, job: &BotJob) -> Result<BotJob> {
        let now = Utc::now();
        let mut rows = self.bot_jobs.write();
        if let Some(key) = job.dedupe_key.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if let Some(existing) = rows
                .iter()
                .find(|j| j.dedupe_key.as_deref() == Some(key))
            {
                return Ok(existing.clone());
            }
        }
        let mut row = job.clone();
        row.id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if row.bot_username.trim().is_empty() {
            return Err(SousouError::Storage("bot job requires bot_username".into()));
        }
        if row.job_kind.trim().is_empty() {
            return Err(SousouError::Storage("bot job requires job_kind".into()));
        }
        if row.state.trim().is_empty() {
            row.state = "queued".to_string();
        }
        if row.payload.is_null() {
            row.payload = serde_json::json!({});
        }
        row.created_at = Some(now);
        row.updated_at = Some(now);
        rows.push(row.clone());
        Ok(row)
    }

    async fn bot_job_exists_by_dedupe_key(&self, dedupe_key: &str) -> Result<bool> {
        let key = dedupe_key.trim();
        if key.is_empty() {
            return Ok(false);
        }
        Ok(self
            .bot_jobs
            .read()
            .iter()
            .any(|j| j.dedupe_key.as_deref() == Some(key)))
    }

    async fn count_bot_jobs_since(
        &self,
        chat_id: i64,
        job_kind: &str,
        template: Option<&str>,
        since: DateTime<Utc>,
    ) -> Result<usize> {
        Ok(self
            .bot_jobs
            .read()
            .iter()
            .filter(|j| {
                j.chat_id == chat_id
                    && j.job_kind == job_kind
                    && j.created_at.is_some_and(|t| t >= since)
                    && template.map_or(true, |tpl| {
                        j.payload.get("template").and_then(|v| v.as_str()) == Some(tpl)
                    })
            })
            .count())
    }

    async fn claim_due_bot_jobs(
        &self,
        bot_username: &str,
        owner: &str,
        limit: usize,
        lease_secs: i64,
    ) -> Result<Vec<BotJob>> {
        let now = Utc::now();
        let lease_until = now + Duration::seconds(lease_secs.max(30));
        let mut rows = self.bot_jobs.write();
        let mut idxs: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, j)| {
                j.bot_username == bot_username
                    && j.run_at <= now
                    && (j.state == "queued"
                        || (j.state == "processing"
                            && j.lease_until.map(|u| u <= now).unwrap_or(true)))
            })
            .map(|(i, _)| i)
            .collect();
        idxs.sort_by(|&a, &b| {
            rows[a]
                .run_at
                .cmp(&rows[b].run_at)
                .then(rows[a].id.cmp(&rows[b].id))
        });
        idxs.truncate(limit.max(1));
        let mut out = Vec::with_capacity(idxs.len());
        for idx in idxs {
            let row = &mut rows[idx];
            row.state = "processing".to_string();
            row.attempts += 1;
            row.lease_owner = Some(owner.to_string());
            row.lease_until = Some(lease_until);
            row.updated_at = Some(now);
            out.push(row.clone());
        }
        Ok(out)
    }

    async fn finish_bot_job(&self, id: i64, owner: &str, state: &str, error: &str) -> Result<bool> {
        let now = Utc::now();
        let mut rows = self.bot_jobs.write();
        let Some(row) = rows.iter_mut().find(|j| j.id == id) else {
            return Ok(false);
        };
        // S-1 租约围栏：只有持有当前租约的 owner 才能结束任务（与 pg 侧 `lease_owner = $2` 一致）。
        if row.lease_owner.as_deref() != Some(owner) {
            return Ok(false);
        }
        row.state = state.to_string();
        row.last_error = error.to_string();
        row.lease_owner = None;
        row.lease_until = None;
        row.updated_at = Some(now);
        if matches!(state, "done" | "failed") {
            row.finished_at = Some(now);
        }
        Ok(true)
    }

    async fn retry_bot_job(&self, id: i64, owner: &str, delay_secs: i64) -> Result<bool> {
        let now = Utc::now();
        let mut rows = self.bot_jobs.write();
        let Some(row) = rows.iter_mut().find(|j| j.id == id) else {
            return Ok(false);
        };
        // S-1 租约围栏：只允许当前 lease owner 重排任务。
        if row.lease_owner.as_deref() != Some(owner) {
            return Ok(false);
        }
        row.state = "queued".to_string();
        row.run_at = now + Duration::seconds(delay_secs.max(1));
        row.lease_owner = None;
        row.lease_until = None;
        row.updated_at = Some(now);
        Ok(true)
    }

    async fn mark_group_event_once(&self, bot_username: &str, chat_id: i64, event_key: &str) -> Result<bool> {
        let mut rows = self.group_events.write();
        let key = (bot_username.to_string(), chat_id, event_key.to_string());
        if rows.contains_key(&key) {
            return Ok(false);
        }
        rows.insert(key, Utc::now());
        Ok(true)
    }

    async fn count_group_messages_since(
        &self,
        chat_ids: &[i64],
        since: DateTime<Utc>,
    ) -> Result<HashMap<i64, i64>> {
        if chat_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let rows = self.group_events.read();
        let mut out: HashMap<i64, i64> = HashMap::new();
        for ((_, chat_id, event_key), at) in rows.iter() {
            // 只数群消息事件（`msg:<id>`），其它 event_key（欢迎/验证等）不算消息。
            if !event_key.starts_with("msg:") || *at < since || !chat_ids.contains(chat_id) {
                continue;
            }
            *out.entry(*chat_id).or_insert(0) += 1;
        }
        Ok(out)
    }

    async fn upsert_admission_review(&self, review: &AdmissionReview) -> Result<AdmissionReview> {
        let now = Utc::now();
        let mut rows = self.admission_reviews.write();
        if let Some(existing) = rows.iter_mut().find(|r| r.chat_id == review.chat_id) {
            existing.chat_username = review.chat_username.clone();
            existing.chat_title = review.chat_title.clone();
            existing.kind = review.kind.clone();
            existing.origin = if review.origin.trim().is_empty() { "user_submit".to_string() } else { review.origin.clone() };
            existing.submitted_by = review.submitted_by;
            existing.member_count = review.member_count;
            existing.bot_admin = review.bot_admin;
            existing.flow_status = if review.flow_status.trim().is_empty() { "pending_review".to_string() } else { review.flow_status.clone() };
            existing.tier = review.tier.trim().to_ascii_uppercase();
            existing.tier_since = review.tier_since;
            existing.review_note = review.review_note.clone();
            existing.reviewed_by = review.reviewed_by;
            existing.reviewed_at = review.reviewed_at;
            existing.source_bot_username = review.source_bot_username.clone();
            existing.ai_result = review.ai_result.clone();
            existing.human_result = review.human_result.clone();
            existing.snapshot = review.snapshot.clone();
            existing.updated_at = Some(now);
            if existing.created_at.is_none() {
                existing.created_at = Some(now);
            }
            return Ok(existing.clone());
        }
        let row = AdmissionReview {
            id: self.next_id.fetch_add(1, Ordering::Relaxed),
            chat_id: review.chat_id,
            chat_username: review.chat_username.clone(),
            chat_title: review.chat_title.clone(),
            kind: review.kind.clone(),
            origin: if review.origin.trim().is_empty() { "user_submit".to_string() } else { review.origin.clone() },
            submitted_by: review.submitted_by,
            member_count: review.member_count,
            bot_admin: review.bot_admin,
            flow_status: if review.flow_status.trim().is_empty() { "pending_review".to_string() } else { review.flow_status.clone() },
            tier: review.tier.trim().to_ascii_uppercase(),
            tier_since: review.tier_since,
            review_note: review.review_note.clone(),
            reviewed_by: review.reviewed_by,
            reviewed_at: review.reviewed_at,
            created_at: Some(now),
            updated_at: Some(now),
            source_bot_username: review.source_bot_username.clone(),
            ai_result: review.ai_result.clone(),
            human_result: review.human_result.clone(),
            snapshot: review.snapshot.clone(),
        };
        rows.push(row.clone());
        Ok(row)
    }

    async fn get_admission_review(&self, id: i64) -> Result<Option<AdmissionReview>> {
        Ok(self.admission_reviews.read().iter().find(|r| r.id == id).cloned())
    }

    async fn get_admission_review_by_chat(&self, chat_id: i64) -> Result<Option<AdmissionReview>> {
        Ok(self.admission_reviews.read().iter().find(|r| r.chat_id == chat_id).cloned())
    }

    async fn list_admission_reviews(
        &self,
        status: Option<&str>,
        kind: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<AdmissionReview>> {
        let mut rows: Vec<AdmissionReview> = self
            .admission_reviews
            .read()
            .iter()
            .filter(|r| status.is_none_or(|s| r.flow_status == s || r.tier.eq_ignore_ascii_case(s)))
            .filter(|r| kind.is_none_or(|k| r.kind == k))
            .cloned()
            .collect();
        rows.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(b.id.cmp(&a.id)));
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }

    async fn review_admission(
        &self,
        id: i64,
        flow_status: &str,
        tier: &str,
        note: &str,
        reviewed_by: i64,
        human_result: Option<&serde_json::Value>,
    ) -> Result<Option<AdmissionReview>> {
        let mut rows = self.admission_reviews.write();
        let Some(row) = rows.iter_mut().find(|r| r.id == id) else {
            return Ok(None);
        };
        row.flow_status = flow_status.to_string();
        row.tier = tier.trim().to_ascii_uppercase();
        row.tier_since = if row.tier.is_empty() { None } else { Some(Utc::now()) };
        row.review_note = note.to_string();
        row.reviewed_by = Some(reviewed_by);
        row.reviewed_at = Some(Utc::now());
        if let Some(h) = human_result {
            row.human_result = h.clone();
        }
        row.updated_at = Some(Utc::now());
        Ok(Some(row.clone()))
    }

    async fn peer_window_stats(
        &self,
        peer_ids: &[i64],
        days: i32,
    ) -> Result<HashMap<i64, PeerWindowStats>> {
        let since = Utc::now() - chrono::Duration::days(days as i64);
        let mut out: HashMap<i64, PeerWindowStats> = HashMap::new();
        for doc in self.docs.iter() {
            if !peer_ids.contains(&doc.peer_id) || doc.published_at < since {
                continue;
            }
            let entry = out.entry(doc.peer_id).or_insert_with(|| PeerWindowStats {
                peer_id: doc.peer_id,
                ..Default::default()
            });
            entry.posts += 1;
            entry.views += doc.views as i64;
            entry.forwards += doc.forwards as i64;
            entry.replies += doc.replies as i64;
        }
        // PG 侧会按 source_group_id 从 search_logs 数 searches；memory 之前漏了这一段。
        for l in self.search_logs.read().iter() {
            let Some(peer_id) = l.source_group_id else { continue };
            if !peer_ids.contains(&peer_id) || l.at < since {
                continue;
            }
            out.entry(peer_id)
                .or_insert_with(|| PeerWindowStats { peer_id, ..Default::default() })
                .searches += 1;
        }
        Ok(out)
    }

    async fn peer_daily_stats(
        &self,
        peer_ids: &[i64],
        days: i32,
    ) -> Result<HashMap<i64, Vec<PeerDayStats>>> {
        let since = Utc::now() - chrono::Duration::days(days as i64);
        let mut out: HashMap<i64, std::collections::BTreeMap<chrono::NaiveDate, PeerDayStats>> =
            HashMap::new();
        // 日桶按北京时间切（与 PG 的 `AT TIME ZONE 'Asia/Shanghai'` 对齐），不是 UTC 自然日。
        for doc in self.docs.iter() {
            if !peer_ids.contains(&doc.peer_id) || doc.published_at < since {
                continue;
            }
            let day = beijing_day(doc.published_at);
            let entry = out
                .entry(doc.peer_id)
                .or_default()
                .entry(day)
                .or_insert_with(|| PeerDayStats {
                    day,
                    ..Default::default()
                });
            entry.posts += 1;
            entry.views += doc.views as i64;
            entry.forwards += doc.forwards as i64;
            entry.replies += doc.replies as i64;
        }
        // PG 侧还会从 search_logs 按 source_group_id 数 searches；memory 之前漏了这一段，
        // 导致同一份数据在内存后端永远为 0（双后端结果不一致）。
        for l in self.search_logs.read().iter() {
            let Some(peer_id) = l.source_group_id else { continue };
            if !peer_ids.contains(&peer_id) || l.at < since {
                continue;
            }
            let day = beijing_day(l.at);
            out.entry(peer_id)
                .or_default()
                .entry(day)
                .or_insert_with(|| PeerDayStats {
                    day,
                    ..Default::default()
                })
                .searches += 1;
        }
        Ok(out
            .into_iter()
            .map(|(peer_id, days)| (peer_id, days.into_values().collect()))
            .collect())
    }

    async fn list_documents_admin(
        &self,
        kinds: &[DocKind],
        limit: usize,
        offset: usize,
    ) -> Result<Vec<IndexedDocument>> {
        let mut rows: Vec<IndexedDocument> = self
            .docs
            .iter()
            .filter(|d| kinds.is_empty() || kinds.contains(&d.value().doc_kind))
            .map(|d| d.value().clone())
            .collect();
        rows.sort_by(|a, b| b.indexed_at.cmp(&a.indexed_at).then(b.doc_id.cmp(&a.doc_id)));
        Ok(rows.into_iter().skip(offset).take(limit).collect())
    }

    async fn save_ranking_snapshot(&self, rank_key: &str, items: &serde_json::Value) -> Result<()> {
        self.ranking_snapshots.write().insert(
            rank_key.to_string(),
            RankingSnapshot {
                rank_key: rank_key.to_string(),
                computed_at: Some(Utc::now()),
                items: items.clone(),
            },
        );
        Ok(())
    }

    async fn get_ranking_snapshot(&self, rank_key: &str) -> Result<Option<RankingSnapshot>> {
        Ok(self.ranking_snapshots.read().get(rank_key).cloned())
    }

    async fn keyword_search_count(
        &self,
        keyword: &str,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<i64> {
        let needle = normalize_keyword(keyword);
        if needle.is_empty() {
            return Ok(0);
        }
        Ok(self
            .search_logs
            .read()
            .iter()
            .filter(|log| log.at >= from && log.at < to && log.query_norm == needle)
            .count() as i64)
    }

    async fn hot_keywords(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        limit: usize,
    ) -> Result<Vec<(String, i64)>> {
        let mut counts: HashMap<String, i64> = HashMap::new();
        for log in self.search_logs.read().iter() {
            if log.at >= from && log.at < to && !log.query_norm.is_empty() {
                *counts.entry(log.query_norm.clone()).or_insert(0) += 1;
            }
        }
        let mut rows: Vec<(String, i64)> = counts.into_iter().collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        rows.truncate(limit);
        Ok(rows)
    }

    async fn search_term_counts(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<SearchTermCount>> {
        let mut counts: HashMap<String, (u64, u64)> = HashMap::new();
        for log in self.search_logs.read().iter() {
            if log.at < from || log.at >= to || log.query_norm.is_empty() {
                continue;
            }
            let entry = counts.entry(log.query_norm.clone()).or_insert((0, 0));
            entry.0 += 1;
            if log.result_count == 0 {
                entry.1 += 1;
            }
        }
        let mut rows: Vec<SearchTermCount> = counts
            .into_iter()
            .map(|(term, (searches, zero_results))| SearchTermCount {
                term,
                searches,
                zero_results,
            })
            .collect();
        rows.sort_by(|a, b| a.term.cmp(&b.term));
        Ok(rows)
    }

    async fn content_term_counts(
        &self,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
        groups: &[ContentTermGroupQuery],
    ) -> Result<ContentTermCounts> {
        let prepared: Vec<(String, Vec<String>)> = groups
            .iter()
            .map(|group| {
                let mut seen = HashSet::new();
                let terms = group
                    .terms
                    .iter()
                    .map(|term| normalize_keyword(term))
                    .filter(|term| !term.is_empty() && seen.insert(term.clone()))
                    .collect();
                (group.group_id.clone(), terms)
            })
            .collect();
        let mut total_docs = 0u64;
        let mut peers: HashSet<i64> = HashSet::new();
        let mut matched: HashMap<String, (u64, HashSet<i64>)> = prepared
            .iter()
            .map(|(id, _)| (id.clone(), (0u64, HashSet::new())))
            .collect();
        for entry in self.docs.iter() {
            let d = entry.value();
            if !d.is_indexed() || matches!(d.doc_kind, DocKind::Channel | DocKind::Group) {
                continue;
            }
            if d.published_at < from || d.published_at >= to {
                continue;
            }
            total_docs += 1;
            if d.peer_id != 0 {
                peers.insert(d.peer_id);
            }
            let text = normalize_keyword(&format!("{} {}", d.title, d.body));
            for (group_id, terms) in &prepared {
                if terms.iter().any(|term| text.contains(term)) {
                    if let Some((count, peer_set)) = matched.get_mut(group_id) {
                        *count += 1;
                        if d.peer_id != 0 {
                            peer_set.insert(d.peer_id);
                        }
                    }
                }
            }
        }
        let groups = groups
            .iter()
            .filter_map(|group| {
                matched.get(&group.group_id).map(|(count, peer_set)| {
                    ContentTermMatchCount {
                        group_id: group.group_id.clone(),
                        matched_docs: *count,
                        matched_peers: peer_set.len() as u64,
                    }
                })
            })
            .collect();
        Ok(ContentTermCounts {
            total_docs,
            total_peers: peers.len() as u64,
            groups,
        })
    }

    async fn append_audit_log(&self, action: &str, target: &str, detail: &serde_json::Value) -> Result<()> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.audit.write().push(AdminAuditEntry {
            id,
            action: action.to_string(),
            target: target.to_string(),
            detail: detail.clone(),
            created_at: Utc::now(),
        });
        Ok(())
    }

    async fn list_audit_log(&self, limit: usize) -> Result<Vec<AdminAuditEntry>> {
        Ok(self.audit.read().iter().rev().take(limit).cloned().collect())
    }

    async fn query_analytics(&self, days: u32, top_n: usize) -> Result<QueryAnalytics> {
        let days = days.clamp(1, 90);
        let since = Utc::now() - Duration::days(days as i64);
        let logs: Vec<MemSearchLog> = self.search_logs.read().iter().filter(|l| l.at >= since).cloned().collect();
        let total = logs.len() as i64;
        let users: HashSet<i64> = logs.iter().filter_map(|l| l.tg_user_id).collect();
        let zero = logs.iter().filter(|l| l.result_count == 0).count() as i64;

        let mut daily: std::collections::BTreeMap<String, (i64, HashSet<i64>, i64)> = Default::default();
        let mut per_query: HashMap<String, (i64, i64)> = HashMap::new();
        let mut per_zero: HashMap<String, i64> = HashMap::new();
        let mut per_bot: HashMap<String, i64> = HashMap::new();
        for l in &logs {
            // 日桶按北京时间（UTC+8）切，与全站口径一致（`since` 仍是滚动窗口）。
            let d = daily
                .entry(beijing_day(l.at).format("%Y-%m-%d").to_string())
                .or_default();
            d.0 += 1;
            if let Some(u) = l.tg_user_id {
                d.1.insert(u);
            }
            let q = l.query.trim().to_lowercase();
            if !q.is_empty() {
                let e = per_query.entry(q.clone()).or_default();
                e.0 += 1;
                e.1 += l.result_count as i64;
                if l.result_count == 0 {
                    d.2 += 1;
                    *per_zero.entry(q).or_default() += 1;
                }
            } else if l.result_count == 0 {
                d.2 += 1;
            }
            *per_bot.entry(l.bot_username.clone()).or_default() += 1;
        }
        let rank = |m: Vec<QueryStat>| {
            let mut m = m;
            m.sort_by(|a, b| b.count.cmp(&a.count).then(a.query.cmp(&b.query)));
            m.truncate(top_n);
            m
        };
        let top_queries = rank(
            per_query
                .iter()
                .map(|(q, (c, r))| QueryStat { query: q.clone(), count: *c, avg_results: *r as f64 / *c as f64 })
                .collect(),
        );
        let zero_result_queries = rank(
            per_zero
                .into_iter()
                .map(|(q, c)| QueryStat { query: q, count: c, avg_results: 0.0 })
                .collect(),
        );
        let mut by_bot: Vec<(String, i64)> = per_bot.into_iter().collect();
        by_bot.sort_by(|a, b| b.1.cmp(&a.1));

        Ok(QueryAnalytics {
            days,
            total_queries: total,
            unique_users: users.len() as i64,
            avg_latency_ms: if total > 0 { logs.iter().map(|l| l.latency_ms as f64).sum::<f64>() / total as f64 } else { 0.0 },
            zero_result_rate: if total > 0 { zero as f64 / total as f64 } else { 0.0 },
            daily: daily
                .into_iter()
                .map(|(day, (q, u, z))| DailyQueryStat { day, queries: q, users: u.len() as i64, zero_result: z })
                .collect(),
            top_queries,
            zero_result_queries,
            by_bot,
        })
    }

    async fn console_daily_stats(&self, days: u32) -> Result<Vec<ConsoleDailyStat>> {
        let days = days.clamp(1, 90);
        let today = Self::today();
        let first_day = today - Duration::days(days as i64 - 1);
        let (window_start, _) = sousou_core::earning::beijing_day_bounds(first_day);
        // 按 day 字符串 (YYYY-MM-DD) 聚合；BTreeMap 保证输出按日升序、且长度恰为 days。
        use std::collections::BTreeMap;
        let mut buckets: BTreeMap<String, ConsoleDailyStat> = BTreeMap::new();
        for i in 0..days {
            let day = (first_day + Duration::days(i as i64)).format("%Y-%m-%d").to_string();
            buckets.insert(day.clone(), ConsoleDailyStat { day, ..Default::default() });
        }
        // 1) 搜索日志：searches / search_users / zero_results / avg_latency
        //    一天内去重用户用临时 HashSet<i64>（不进 ConsoleDailyStat）。
        let logs = self.search_logs.read();
        let mut day_users: HashMap<String, HashSet<i64>> = HashMap::new();
        let mut lat_sum: HashMap<String, (u64, u64)> = HashMap::new(); // (sum_ms, count)
        // 当天耗时的原始样本，用于算 P95（口径同 dashboard.js 的 ttsP95）。
        let mut lat_samples: HashMap<String, Vec<u64>> = HashMap::new();
        let mut first_seen: HashMap<i64, DateTime<Utc>> = HashMap::new();
        for l in logs.iter() {
            // 全历史首次搜索时间：用于 new_users（不受 window 过滤影响）。
            if let Some(uid) = l.tg_user_id {
                first_seen
                    .entry(uid)
                    .and_modify(|t| {
                        if l.at < *t {
                            *t = l.at;
                        }
                    })
                    .or_insert(l.at);
            }
            if l.at < window_start {
                continue;
            }
            let key = beijing_day(l.at).format("%Y-%m-%d").to_string();
            let Some(b) = buckets.get_mut(&key) else { continue };
            b.searches += 1;
            if l.result_count == 0 {
                b.zero_results += 1;
            }
            if let Some(uid) = l.tg_user_id {
                day_users.entry(key.clone()).or_default().insert(uid);
            }
            let e = lat_sum.entry(key.clone()).or_insert((0, 0));
            e.0 += l.latency_ms;
            e.1 += 1;
            lat_samples.entry(key).or_default().push(l.latency_ms);
        }
        drop(logs);
        for (key, b) in buckets.iter_mut() {
            if let Some(us) = day_users.get(key) {
                b.search_users = us.len() as i64;
            }
            if let Some((sum, n)) = lat_sum.get(key) {
                b.avg_latency_ms = if *n > 0 { *sum as f64 / *n as f64 } else { 0.0 };
            }
            // P95：当天 latency 升序排列后取 ceil(n*0.95)-1 号元素（同 dashboard.js ttsP95）。
            if let Some(samples) = lat_samples.get_mut(key) {
                samples.sort_unstable();
                let n = samples.len();
                let idx = if n == 0 { 0 } else { ((n as f64) * 0.95).ceil() as usize - 1 };
                let idx = idx.min(n.saturating_sub(1));
                b.p95_latency_ms = if n > 0 { samples[idx] as f64 } else { 0.0 };
            }
        }
        // 2) new_users：全历史首次搜索日期落在窗口内的用户，按首次搜索日归属。
        for (_uid, t) in first_seen.iter() {
            if *t < window_start {
                continue;
            }
            let key = beijing_day(*t).format("%Y-%m-%d").to_string();
            if let Some(b) = buckets.get_mut(&key) {
                b.new_users += 1;
            }
        }
        // 3) 资金流水：ad_spend / usdt_deposit。
        for t in self.ledger.read().iter() {
            if t.created_at < window_start {
                continue;
            }
            let key = beijing_day(t.created_at).format("%Y-%m-%d").to_string();
            let Some(b) = buckets.get_mut(&key) else { continue };
            if t.tx_kind == "ad_spend" {
                b.ad_spend_cents += -t.amount_cents;
            } else if t.tx_kind == "usdt_deposit" {
                b.recharged_cents += t.amount_cents;
            }
        }
        Ok(buckets.into_values().collect())
    }
}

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
                .record_search_log(Some(uid), None, "bot", q, "all", 1, 1, "private")
                .await
                .unwrap();
        }
        storage
            .record_search_log(None, None, "bot", "anonymous", "all", 1, 1, "private")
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

