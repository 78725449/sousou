use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

/// Category tabs supported in Telegram search UI and API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DocKind {
    #[default]
    Channel,
    Group,
    Bot,
    Video,
    File,
    Audio,
    Photo,
    Post,
    Article,
    Sticker,
}

impl DocKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Channel => "channel",
            Self::Group => "group",
            Self::Bot => "bot",
            Self::Video => "video",
            Self::File => "file",
            Self::Audio => "audio",
            Self::Photo => "photo",
            Self::Post => "post",
            Self::Article => "article",
            Self::Sticker => "sticker",
        }
    }

    /// 对外结果分支：只有三支 — channel | group | content。
    /// 视频 / 贴纸 / 图片 / 音频 / 文件 / 文章 / 帖子 都是 content 的子类型（用 facet 筛选）。
    pub fn branch(&self) -> &'static str {
        match self {
            Self::Channel => "channel",
            Self::Group => "group",
            Self::Bot => "bot",
            Self::Video
            | Self::File
            | Self::Audio
            | Self::Photo
            | Self::Post
            | Self::Article
            | Self::Sticker => "content",
        }
    }

    /// All doc kinds belonging to a branch code (None for unknown codes).
    pub fn kinds_for_branch(branch: &str) -> Option<&'static [DocKind]> {
        match branch {
            "channel" => Some(&[DocKind::Channel]),
            "group" => Some(&[DocKind::Group]),
            "bot" => Some(&[DocKind::Bot]),
            "content" => Some(&[
                DocKind::Video,
                DocKind::File,
                DocKind::Audio,
                DocKind::Photo,
                DocKind::Post,
                DocKind::Article,
                DocKind::Sticker,
            ]),
            _ => None,
        }
    }

    pub fn from_str_lossy(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "channel" => Some(Self::Channel),
            "group" => Some(Self::Group),
            "bot" => Some(Self::Bot),
            "video" => Some(Self::Video),
            "file" => Some(Self::File),
            "audio" => Some(Self::Audio),
            "photo" => Some(Self::Photo),
            "post" => Some(Self::Post),
            "article" => Some(Self::Article),
            "sticker" => Some(Self::Sticker),
            _ => None,
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Self::Channel => "📢",
            Self::Group => "👥",
            Self::Bot => "🤖",
            Self::Video => "🎬",
            Self::File => "📁",
            Self::Audio => "🎵",
            Self::Photo => "🖼",
            Self::Post => "💬",
            Self::Article => "📄",
            Self::Sticker => "🏷",
        }
    }
}

/// Targeted video vertical sub-filters (anti-bait & high-quality media quick tabs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VideoSubFilter {
    #[default]
    All,
    /// Full-length videos >= 15 minutes (900s)
    LongForm15m,
    /// High definition >= 1080p / 4K
    Hd4K,
    /// Chinese subtitled ("中字" / "字幕")
    Subtitled,
    /// Multi-video collection / archive pack
    CollectionPack,
}

impl VideoSubFilter {
    pub fn code(&self) -> &'static str {
        match self {
            Self::All => "all",
            Self::LongForm15m => "long",
            Self::Hd4K => "hd",
            Self::Subtitled => "sub",
            Self::CollectionPack => "pack",
        }
    }

    pub fn from_code(s: &str) -> Self {
        match s {
            "long" => Self::LongForm15m,
            "hd" => Self::Hd4K,
            "sub" => Self::Subtitled,
            "pack" => Self::CollectionPack,
            _ => Self::All,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SortMode {
    #[default]
    Relevance,
    Newest,
    Popular,
}

impl SortMode {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Relevance => "rel",
            Self::Newest => "new",
            Self::Popular => "hot",
        }
    }

    pub fn from_code(s: &str) -> Self {
        match s {
            "new" => Self::Newest,
            "hot" => Self::Popular,
            _ => Self::Relevance,
        }
    }
}

/// Bot operating mode for multi-bot matrix anti-iOS restriction strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BotProfileMode {
    /// Protects main bot from Apple App Store `restricted_on_ios` block; redirects explicit queries to companion sub-bot.
    SafeIos,
    /// Unrestricted full video/resource search bot.
    #[default]
    FullAccess,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MediaMeta {
    pub duration_secs: Option<u32>,
    pub file_size_bytes: Option<u64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
    pub has_chinese_sub: bool,
    pub is_collection_pack: bool,
    pub has_direct_media: bool,
    pub author: Option<String>,
}

impl MediaMeta {
    pub fn is_hd_or_4k(&self) -> bool {
        self.height.unwrap_or(0) >= 1080 || self.width.unwrap_or(0) >= 1920
    }

    pub fn human_size(&self) -> Option<String> {
        let bytes = self.file_size_bytes?;
        if bytes >= 1024 * 1024 * 1024 {
            Some(format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0)))
        } else if bytes >= 1024 * 1024 {
            Some(format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0)))
        } else if bytes >= 1024 {
            Some(format!("{} KB", bytes / 1024))
        } else {
            Some(format!("{} B", bytes))
        }
    }

    pub fn human_duration(&self) -> Option<String> {
        let secs = self.duration_secs?;
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        let s = secs % 60;
        if h > 0 {
            Some(format!("{:02}:{:02}:{:02}", h, m, s))
        } else {
            Some(format!("{:02}:{:02}", m, s))
        }
    }
}

/// What a peer's indexed posts look like, for the content-quality score.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ContentStats {
    pub posts: usize,
    /// Posts with real text (30+ chars) or media.
    pub substantive: usize,
    pub last_post: Option<DateTime<Utc>>,
    pub avg_post_views: f64,
    /// Posts that were at least a day old when crawled (their views had settled) and their
    /// average views. Fresh posts of a busy channel understate how widely it is read.
    #[serde(default)]
    pub mature_posts: usize,
    #[serde(default)]
    pub mature_avg_views: f64,
    /// How often our own users were shown this peer's results, and clicked them.
    #[serde(default)]
    pub impressions: u64,
    #[serde(default)]
    pub clicks: u64,
}

fn default_quality_score() -> f64 {
    0.5
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TgPeer {
    pub id: i64,
    pub username: Option<String>,
    pub invite_hash: Option<String>,
    pub peer_type: String,
    pub title: String,
    pub about: String,
    pub member_count: i32,
    pub online_count: i32,
    pub avg_views: f64,
    pub active_posters_ratio: f64,
    pub tgcred_score: f64,
    /// Content quality 0..1 (engagement, reach, activity, substance); derived, recomputed
    /// periodically. 0.5 until first computed.
    #[serde(default = "default_quality_score")]
    pub quality_score: f64,
    pub impersonation_risk: bool,
    pub is_nsfw: bool,
    pub simhash: u64,
    pub status: String,
    pub resident_account_id: Option<String>,
    pub last_crawled_msg_id: i32,
    pub last_message_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedDocument {
    pub doc_id: String,
    pub doc_kind: DocKind,
    pub peer_id: i64,
    pub peer_username: Option<String>,
    pub peer_title: String,
    pub message_id: Option<i64>,
    pub url: String,
    pub title: String,
    pub body: String,
    /// Normalized video/resource codes e.g. ["SSNI-888", "SSNI888", "FC2-PPV-1234567"]
    pub media_codes: Vec<String>,
    pub media_meta: MediaMeta,
    /// Cross-channel video content fingerprint (duration + resolution + size bucket)
    pub media_fingerprint: u64,
    pub is_nsfw: bool,
    pub has_vector: bool,
    pub views: i32,
    pub forwards: i32,
    pub replies: i32,
    pub impressions: u64,
    pub clicks: u64,
    pub simhash: u64,
    pub published_at: DateTime<Utc>,
    pub indexed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Forward,
    Recommendation,
    Mention,
    Link,
}

impl EdgeKind {
    pub fn base_weight(&self) -> f64 {
        match self {
            Self::Forward => 1.0,
            Self::Recommendation => 0.75,
            Self::Mention => 0.45,
            Self::Link => 0.35,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Forward => "forward",
            Self::Recommendation => "recommendation",
            Self::Mention => "mention",
            Self::Link => "link",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphEdge {
    pub src_peer_id: i64,
    pub dst_peer_id: i64,
    pub edge_kind: EdgeKind,
    pub weight: f64,
}

/// Search request entering the Twitter Home-Mixer style CandidatePipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchRequest {
    pub raw_query: String,
    pub category_filter: Option<DocKind>,
    /// Legacy video facet; `facets["video"]` takes precedence when set (R-11).
    pub video_filter: VideoSubFilter,
    /// Generic facet selection: facet key -> facet code (e.g. {"video": "long"}).
    #[serde(default)]
    pub facets: BTreeMap<String, String>,
    pub sort_mode: SortMode,
    pub page: usize,
    pub page_size: usize,
    pub tg_user_id: Option<i64>,
    pub source_group_id: Option<i64>,
    pub bot_profile: BotProfileMode,
    pub explain: bool,
    /// 对外分支筛选：channel | group | video | content | sticker（R-11 规范化）。
    #[serde(default)]
    pub branch_filter: Option<String>,
    /// 过滤未成年内容（结果页 🔞/🔄 过滤按钮）。
    #[serde(default)]
    pub minor_filter: bool,
}

impl Default for SearchRequest {
    fn default() -> Self {
        Self {
            raw_query: String::new(),
            category_filter: None,
            video_filter: VideoSubFilter::All,
            facets: BTreeMap::new(),
            sort_mode: SortMode::Relevance,
            page: 1,
            page_size: 10,
            tg_user_id: None,
            source_group_id: None,
            bot_profile: BotProfileMode::FullAccess,
            explain: false,
            branch_filter: None,
            minor_filter: false,
        }
    }
}

impl SearchRequest {
    /// Effective facet code for `key`: the generic `facets` map wins; the legacy
    /// `video_filter` field stays as the fallback for `"video"` (R-11).
    pub fn facet_code(&self, key: &str) -> Option<&str> {
        if let Some(code) = self.facets.get(key) {
            if !code.is_empty() {
                return Some(code.as_str());
            }
        }
        if key == "video" {
            return Some(self.video_filter.code());
        }
        None
    }

    /// The selected result branch (`all`/empty/none => None).
    pub fn branch(&self) -> Option<&str> {
        self.branch_filter
            .as_deref()
            .map(str::trim)
            .filter(|b| !b.is_empty() && *b != "all")
    }

    /// Content sub-type facet: `facets["kind"]` = video | photo | audio | file | article | post | sticker.
    pub fn kind_filter(&self) -> Option<DocKind> {
        self.facets.get("kind").and_then(|c| DocKind::from_str_lossy(c))
    }
}

#[cfg(test)]
mod branch_tests {
    use super::DocKind;

    #[test]
    fn branches_are_three_and_content_holds_the_subtypes() {
        assert_eq!(DocKind::Channel.branch(), "channel");
        assert_eq!(DocKind::Group.branch(), "group");
        assert_eq!(DocKind::Bot.branch(), "bot");
        assert_eq!(DocKind::kinds_for_branch("bot"), Some(&[DocKind::Bot][..]));
        for k in [
            DocKind::Video,
            DocKind::File,
            DocKind::Audio,
            DocKind::Photo,
            DocKind::Post,
            DocKind::Article,
            DocKind::Sticker,
        ] {
            assert_eq!(k.branch(), "content");
        }
        let content = DocKind::kinds_for_branch("content").unwrap();
        assert!(content.contains(&DocKind::Video));
        assert!(content.contains(&DocKind::Post));
        assert!(DocKind::kinds_for_branch("video").is_none());
        assert!(DocKind::kinds_for_branch("sticker").is_none());
        assert!(DocKind::kinds_for_branch("nope").is_none());
        assert_eq!(DocKind::from_str_lossy("sticker"), Some(DocKind::Sticker));
    }

    #[test]
    fn kind_facet_selects_a_content_subtype() {
        let mut req = super::SearchRequest::default();
        req.facets.insert("kind".into(), "video".into());
        assert_eq!(req.kind_filter(), Some(DocKind::Video));
        req.facets.insert("kind".into(), "nope".into());
        assert_eq!(req.kind_filter(), None);
    }
}

/// Hydrated query enriched by QueryHydrator.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HydratedQuery {
    pub raw_query: String,
    pub normalized_text: String,
    pub expanded_terms: Vec<String>,
    pub extracted_codes: Vec<String>,
    pub query_vector: Option<Vec<f32>>,
    pub inferred_nsfw_intent: bool,
    pub user_category_affinity: HashMap<DocKind, f64>,
    pub forced_peer_username: Option<String>,
    /// How much this user goes for adult content, learned from their searches and clicks:
    /// 0..1 (`None`: unknown user, treated as 0.5). Adult results rank up or down with it;
    /// being adult never lowers a result otherwise.
    pub adult_affinity: Option<f64>,
}

/// Full white-box score decomposition exposed to the Web Admin Explain Inspector.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScoreBreakdown {
    pub rrf_base: f64,
    pub media_code_exact_boost: f64,
    pub bm25_component: f64,
    pub vector_component: f64,
    pub tgcred_component: f64,
    pub video_quality_component: f64,
    pub engagement_component: f64,
    #[serde(default)]
    #[serde(alias = "audience_component")]
    pub quality_component: f64,
    #[serde(default)]
    pub interest_component: f64,
    pub freshness_component: f64,
    pub bayesian_ctr_component: f64,
    pub user_affinity_component: f64,
    pub impersonation_penalty: f64,
    pub bait_clip_penalty: f64,
    /// R-21: exact-keyword target boost (paid placement + sort weight).
    #[serde(default)]
    pub keyword_boost: f64,
    pub final_score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RankedHit {
    pub document: IndexedDocument,
    pub peer_tgcred: f64,
    pub peer_member_count: i32,
    pub impersonation_warning: bool,
    pub is_short_preview_clip: bool,
    pub folded_similar_count: usize,
    pub score: f64,
    pub breakdown: Option<ScoreBreakdown>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SponsoredSlot {
    pub campaign_id: i64,
    pub title: String,
    pub target_url: String,
    pub advertiser: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub query: String,
    pub normalized_query: String,
    pub extracted_codes: Vec<String>,
    pub total_candidates: usize,
    pub page: usize,
    pub page_size: usize,
    pub has_next_page: bool,
    pub safe_ios_filtered_count: usize,
    pub latency_ms: u64,
    pub top_ad: Option<SponsoredSlot>,
    pub button_sponsor: Option<SponsoredSlot>,
    pub hits: Vec<RankedHit>,
}

/// Group bot configuration (anti-flood auto-delete & privacy opt-in) + R-23 modules.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GroupSettings {
    pub chat_id: i64,
    pub chat_title: String,
    pub chat_username: Option<String>,
    pub owner_tg_uid: i64,
    /// "all" | "prefix" | "off"
    pub trigger_mode: String,
    pub auto_delete_secs: u32,
    pub allow_public_index: bool,
    pub safe_mode: bool,
    /// Welcome message config (text / buttons / media), edited from the console/bot.
    #[serde(default)]
    pub welcome_config: Option<serde_json::Value>,
    /// Join captcha gate switch.
    #[serde(default)]
    pub captcha_enabled: bool,
    /// Words the group bot deletes on sight.
    #[serde(default)]
    pub shield_words: Vec<String>,
    /// Timed ad slots config.
    #[serde(default)]
    pub timed_ads: Option<serde_json::Value>,
    /// Bot menu overrides for this group.
    #[serde(default)]
    pub menu_config: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AdCampaign {
    pub id: i64,
    pub owner_tg_uid: i64,
    pub advertiser: String,
    /// "top_keyword" | "button_sponsor" | "inline_top"
    pub placement: String,
    pub keywords: Vec<String>,
    pub match_mode: String,
    pub title: String,
    pub target_url: String,
    pub is_nsfw: bool,
    pub bid_cpm_cents: i32,
    pub daily_budget_cents: i32,
    pub spent_today_cents: i32,
    pub impressions: u64,
    pub clicks: u64,
    /// "pending" | "approved" | "rejected"
    pub audit_status: String,
    pub is_active: bool,
    /// Lifetime spend actually billed (cents). Read-only from the API's point of view.
    #[serde(default)]
    pub total_spent_cents: i64,
    /// Reviewer note shown to the advertiser when a campaign is rejected.
    #[serde(default)]
    pub review_note: String,
}

impl AdCampaign {
    /// Self-serve campaigns are billed against the owner's ad wallet; campaigns with
    /// `owner_tg_uid == 0` are house/offline-paid sponsorships entered by an admin.
    pub fn is_wallet_billed(&self) -> bool {
        self.owner_tg_uid != 0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WalletAccount {
    pub tg_user_id: i64,
    pub ad_balance_cents: i64,
    pub earning_balance_cents: i64,
    pub total_recharged_cents: i64,
    pub total_earned_cents: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrawlerAccount {
    pub id: String,
    pub phone_masked: String,
    pub session_path: String,
    pub proxy_url: Option<String>,
    pub status: String,
    pub flood_wait_until: Option<DateTime<Utc>>,
    pub joined_groups_count: i32,
    pub daily_joins: i32,
    pub total_crawled: u64,
    pub health_score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrawlTask {
    pub target: String,
    pub source: String,
    pub priority: i32,
    pub submitted_by: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerPreviewCard {
    pub peer: TgPeer,
    pub top_documents: Vec<IndexedDocument>,
    pub similar_peers: Vec<TgPeer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SystemMetrics {
    pub total_peers: usize,
    pub total_documents: usize,
    pub total_videos: usize,
    pub queued_crawl_tasks: usize,
    pub healthy_crawler_accounts: usize,
    pub active_ad_campaigns: usize,
    pub queries_today: u64,
}

// ============================================================================
// Admin console: ledger, withdrawals, moderation, analytics
// ============================================================================

/// Which wallet bucket a ledger entry moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BalanceKind {
    /// Advertiser prepaid balance (spent by keyword auctions).
    Ad,
    /// Group-owner UV earnings (withdrawable or swappable 1:1 into `Ad`).
    Earning,
}

impl BalanceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            BalanceKind::Ad => "ad",
            BalanceKind::Earning => "earning",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalletTransaction {
    pub tx_id: String,
    pub tg_user_id: i64,
    /// usdt_deposit | admin_credit | admin_debit | ad_spend | group_uv_reward |
    /// earning_to_ad_swap | withdraw_request | withdraw_refund
    pub tx_kind: String,
    /// Signed amount applied to `balance_kind` (negative = money leaving that bucket).
    pub amount_cents: i64,
    pub balance_kind: String,
    pub memo: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WithdrawalRequest {
    pub id: i64,
    pub tg_user_id: i64,
    pub amount_cents: i64,
    /// "TRC20" | "TON"
    pub chain: String,
    pub address: String,
    /// "pending" | "paid" | "rejected"
    pub status: String,
    pub payout_tx_hash: Option<String>,
    pub reject_reason: Option<String>,
    pub created_at: DateTime<Utc>,
    pub processed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentOrder {
    pub order_id: String,
    pub tg_user_id: i64,
    pub provider: String,
    pub amount_cents: i64,
    pub fiat_currency: String,
    pub fiat_amount: f64,
    pub token: String,
    pub network: String,
    pub trade_id: Option<String>,
    pub payment_url: Option<String>,
    pub receive_address: Option<String>,
    pub block_transaction_id: Option<String>,
    /// created | pending | paid | expired | failed
    pub status: String,
    pub paid_cents: i64,
    pub error: Option<String>,
    pub raw_create: Option<Value>,
    pub raw_callback: Option<Value>,
    pub created_at: DateTime<Utc>,
    pub expires_at: Option<DateTime<Utc>>,
    pub paid_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContentReport {
    pub id: i64,
    pub reporter_uid: Option<i64>,
    /// Free-form target as typed by the reporter: `@username`, t.me link or peer id.
    pub target: String,
    pub reason: String,
    /// "open" | "resolved" | "dismissed"
    pub status: String,
    pub resolution: Option<String>,
    pub created_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlacklistRule {
    pub id: i64,
    pub rule_type: String,
    pub pattern: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerAdminView {
    #[serde(flatten)]
    pub peer: TgPeer,
    pub doc_count: i64,
    pub review: Option<PeerReview>,
}

/// Latest curation verdict for a peer.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerReview {
    pub peer_id: i64,
    /// "accept" | "reject" | "review"
    pub verdict: String,
    /// e.g. "gambling", "off_language", "csam", "alias"
    pub reason_code: String,
    /// "rules" | "ai" | "admin"
    pub source: String,
    pub note: String,
    pub reviewed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminAuditEntry {
    pub id: i64,
    pub action: String,
    pub target: String,
    pub detail: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct QueryStat {
    pub query: String,
    pub count: i64,
    pub avg_results: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DailyQueryStat {
    /// YYYY-MM-DD (UTC)
    pub day: String,
    pub queries: i64,
    pub users: i64,
    pub zero_result: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct QueryAnalytics {
    pub days: u32,
    pub total_queries: i64,
    pub unique_users: i64,
    pub avg_latency_ms: f64,
    pub zero_result_rate: f64,
    pub daily: Vec<DailyQueryStat>,
    pub top_queries: Vec<QueryStat>,
    /// High-demand queries with no results: the most direct signal of what to crawl next.
    pub zero_result_queries: Vec<QueryStat>,
    pub by_bot: Vec<(String, i64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FinanceSummary {
    pub total_ad_balance_cents: i64,
    pub total_earning_balance_cents: i64,
    pub total_recharged_cents: i64,
    pub ad_spend_today_cents: i64,
    pub pending_withdrawals: i64,
    pub pending_withdrawal_cents: i64,
    pub pending_ad_reviews: i64,
    pub open_reports: i64,
    /// Channels held by curation for a human decision.
    #[serde(default)]
    pub pending_peer_reviews: i64,
}


// ---------------------------------------------------------------------------
// Data-driven dimensions (R-15): categories / facets / quick_filters
// ---------------------------------------------------------------------------

/// A directory / content category (rows in `categories`, editable from the console).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Category {
    pub id: i64,
    pub slug: String,
    pub name: String,
    pub parent_id: Option<i64>,
    pub vertical: String,
    pub sort: i32,
    pub enabled: bool,
}

/// A facet definition: `key` is the facet dimension (e.g. "kind", "video") and
/// `code` is the selectable value (e.g. "video", "long").
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Facet {
    pub id: i64,
    pub vertical: String,
    pub key: String,
    pub code: String,
    pub label: String,
    pub sort: i32,
    pub enabled: bool,
}

/// A quick-filter chip shown in the bot, bound to a facet (`facet_key` + `code`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct QuickFilter {
    pub id: i64,
    pub vertical: String,
    pub facet_key: String,
    pub code: String,
    pub label: String,
    pub sort: i32,
    pub enabled: bool,
}


/// Keyword library row (R-20): an exact search term with an optional purchase price.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Keyword {
    pub id: i64,
    pub title: String,
    pub money_cents: i64,
    /// Times this exact keyword was searched (search demand signal).
    pub sea: i64,
    pub enabled: bool,
}

/// Keyword -> peer weight row (R-20). Active `paid_until` = paid top placement
/// (kbindex `payadv`), `sort` = manual ordering weight (kbindex `sort`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KeywordTarget {
    pub id: i64,
    pub keyword_id: i64,
    pub peer_id: i64,
    pub sort: i32,
    pub paid_until: Option<DateTime<Utc>>,
}


/// A candidate channel/group link discovered for a keyword (P3). Discovery only records
/// links; harvesting their content is gated by an explicit switch (no auto crawl).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DiscoveryLink {
    pub id: i64,
    pub keyword: String,
    /// aggregate | submission | snowball | directory | manual
    pub source: String,
    pub username: String,
    pub title: String,
    pub member_count: i32,
    /// channel | group | bot
    pub kind: String,
    /// pending | queued | harvested | skipped
    pub harvest_state: String,
    pub discovered_at: Option<DateTime<Utc>>,
}


// ---------------------------------------------------------------------------
// P3: federation snapshots, collector nodes, menu orchestration, rankings
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct KeywordSnapshot {
    pub id: i64,
    pub keyword: String,
    pub engine: String,
    pub fetched_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FederatedItem {
    pub id: i64,
    pub snapshot_id: i64,
    pub position: i32,
    pub username: String,
    pub title: String,
    pub member_count: i32,
    pub kind: String,
    pub state: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CollectorNode {
    pub node_id: String,
    pub capabilities: Vec<String>,
    pub last_heartbeat: Option<DateTime<Utc>>,
}

/// A bot/web menu entry (编排层): slot = row, sort = order inside the row.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MenuItem {
    pub id: i64,
    pub slot: i32,
    pub sort: i32,
    pub label: String,
    pub icon: String,
    /// hot_keywords | category_list | ranking_index | page | action
    pub kind: String,
    pub payload: serde_json::Value,
    pub visibility: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RankingDef {
    pub key: String,
    pub title: String,
    /// most_active | hot_updating | new_quality
    pub metric: String,
    pub filter: serde_json::Value,
    pub limit_n: i32,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RankingSnapshot {
    pub rank_key: String,
    pub computed_at: Option<DateTime<Utc>>,
    pub items: serde_json::Value,
}
