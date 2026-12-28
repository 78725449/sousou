//! 核心领域模型（DocKind / VideoSubFilter / SortMode / TgPeer / MediaMeta …）。

use crate::source::{CrawlMeta, CrawlSource};
use crate::traffic::{EntryKind, IdentitySource};
use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveDate, TimeZone, Utc};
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

impl BotProfileMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::SafeIos => "safe_ios",
            Self::FullAccess => "full_access",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw.trim() {
            "safe_ios" => Self::SafeIos,
            _ => Self::FullAccess,
        }
    }
}

/// 子 Bot 实例（用户自建）：与主 Bot 共用菜单树、PageView、搜索引擎与钱包，
/// 这里只保存“渠道身份 + Token + 资料约束状态”。渠道 = Bot，来源 = owner_tg_uid。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotInstance {
    pub bot_username: String,
    /// Telegram Bot 数字 ID（getMe 返回；旧数据可能为空）。
    #[serde(default)]
    pub bot_id: Option<i64>,
    /// 绑定人 / 来源（Telegram 用户 ID）；管理后台手工绑定时可为空。
    pub owner_tg_uid: Option<i64>,
    /// Bot 显示名称：可修改，但必须包含当前品牌关键词。
    pub bot_name: String,
    /// 加密后的 Bot Token（`v1:` 前缀）；禁止返回给前端。
    #[serde(skip_serializing)]
    pub token_cipher: String,
    /// 仅用于后台识别的脱敏 Token（`123456:***`）。
    pub token_masked: String,
    #[serde(default)]
    pub profile_mode: BotProfileMode,
    pub companion_bot_username: Option<String>,
    /// ?? BOT ????? BOT ?????? BOT ? None?
    #[serde(default)]
    pub parent_bot_username: Option<String>,
    pub is_active: bool,
    /// 资料是否与平台强制模板一致（名称 + 简介 + 描述）。
    #[serde(default = "default_true")]
    pub profile_aligned: bool,
    /// 最近一次巡检发现不一致的字段：name / short_description / description。
    #[serde(default)]
    pub profile_drift: Vec<String>,
    /// 资料漂移时暂停收益相关能力，重新对齐后恢复。
    #[serde(default = "default_true")]
    pub revenue_enabled: bool,
    pub last_profile_check_at: Option<DateTime<Utc>>,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub total_queries: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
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
fn default_resource_tier() -> String {
    String::new()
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
    /// 评级：G 浅收录（AI 通过）、F 全量收录（人工确认）、E 新秀期满、D 预留；空串=未评级。
    #[serde(default = "default_resource_tier")]
    pub tier: String,
    /// 进入当前评级的时间；新秀榜 30 天窗口以 F 的 `tier_since` 起算。
    #[serde(default)]
    pub tier_since: Option<DateTime<Utc>>,
    pub resident_account_id: Option<String>,
    pub last_crawled_msg_id: i32,
    pub last_message_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

/// 全局可见性状态：唯一两态（索引开关即状态）。
pub const PEER_STATUS_INDEXED: &str = "indexed";
pub const PEER_STATUS_HIDDEN: &str = "hidden";

impl TgPeer {
    /// 是否对外可搜（已索引）。
    pub fn is_indexed(&self) -> bool {
        self.status == PEER_STATUS_INDEXED
    }
    /// 已评级（G/F/E/D 都算收录；空串=未评级/未收录）。
    pub fn is_collected_tier(&self) -> bool {
        matches!(self.tier.trim().to_ascii_uppercase().as_str(), "D" | "E" | "F" | "G")
    }

    /// 全量收录（F 及 F 后生命周期 E/D）且当前对外可见：Bot 管理员增量监听的前提。
    pub fn is_full_collected(&self) -> bool {
        self.is_indexed()
            && matches!(self.tier.trim().to_ascii_uppercase().as_str(), "D" | "E" | "F")
    }

    /// 搜索层级：D=4 > E=3 > F=2 > G=1 > 未评级=0。
    pub fn search_tier_rank(&self) -> u8 {
        match self.tier.trim().to_ascii_uppercase().as_str() {
            "D" => 4,
            "E" => 3,
            "F" => 2,
            "G" => 1,
            _ => 0,
        }
    }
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
    /// 内容独立评级：空串 / G / F（算法后续实现）。
    #[serde(default)]
    pub tier: String,
    pub views: i32,
    pub forwards: i32,
    pub replies: i32,
    /// C-3：消息 reactions 的当前总数（Bot API `message_reaction_count` / `message_reaction` 更新）。
    /// 0 = 未接入或没有 reaction（匿名计数事件才带精确总数；普通反应事件按增量累加）。
    #[serde(default)]
    pub reactions: i32,
    pub impressions: u64,
    pub clicks: u64,
    pub simhash: u64,
    /// 内容可见性：indexed 已索引 / hidden 已隐藏（与主体状态同口径）。
    #[serde(default = "default_doc_status")]
    pub status: String,
    /// 门禁隐藏原因（空串 = 通过门禁）；见 `GateReason::code()`。
    #[serde(default)]
    pub gate_reason: String,
    pub published_at: DateTime<Utc>,
    pub indexed_at: DateTime<Utc>,
}

fn default_doc_status() -> String {
    PEER_STATUS_INDEXED.to_string()
}

impl IndexedDocument {
    pub fn is_indexed(&self) -> bool {
        self.status != PEER_STATUS_HIDDEN
    }
}

/// 用户展示资料缓存（昵称 / @username）。身份唯一事实仍是 `tg_user_id`。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TgUserProfile {
    pub tg_user_id: i64,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub nickname: String,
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

/// 每页条数的权威常量（2026-12-27 收口）。
///
/// 三个展示面各有自己的每页条数——不是「重复定义」，但此前散落硬编码：
/// - Bot 私聊/群/菜单回调/预览（`features/search/service.rs`、`callbacks.rs`、`handlers/preview.rs`）
/// - Inline 查询（`handlers/inline.rs`）
/// - Admin MiniApp（`admin/lib.rs`）
/// 新增入口请引用常量，禁止再写裸数字。
pub const BOT_PAGE_SIZE: usize = 8;
pub const INLINE_PAGE_SIZE: usize = 20;
pub const MINIAPP_PAGE_SIZE: usize = 15;
/// `SearchRequest::default()` 的 page_size（未显式指定时）。
pub const DEFAULT_PAGE_SIZE: usize = 10;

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
    /// 版本化翻页游标；缺省为首次搜索，旧 `page` 请求字段已退役。
    #[serde(default)]
    pub cursor: Option<String>,
    pub page_size: usize,
    pub tg_user_id: Option<i64>,
    pub source_group_id: Option<i64>,
    pub bot_profile: BotProfileMode,
    /// 真实渠道（Bot 用户名），用于 search_logs 遥测与渠道归因；不参与排序。
    #[serde(default)]
    pub bot_username: String,
    pub explain: bool,
    /// 对外分支筛选：channel | group | video | content | sticker（R-11 规范化）。
    #[serde(default)]
    pub branch_filter: Option<String>,
    /// 过滤未成年内容（结果页 🔞/🔄 过滤按钮）。
    #[serde(default)]
    pub minor_filter: bool,
    /// 是否计入 search_logs（热搜统计）；翻页 / 筛选 / feed 预置查询不重复记。
    #[serde(default = "default_search_log_on")]
    pub record_search_log: bool,
    /// 首屏用户搜索任务 ID；同一任务重跑聚合时由存储层幂等去重。
    #[serde(default)]
    pub search_task_id: Option<i64>,
    /// 统一入口类型（EntryKind::as_str）：bot_private / own_search_group / miniapp / inline_query / deep_link ...
    #[serde(default)]
    pub entry_kind: String,
    /// 统一流量令牌（深链/互推/群验证等入口带入）。
    #[serde(default)]
    pub traffic_token: Option<String>,
    /// 身份来源（IdentitySource::as_str）。
    #[serde(default)]
    pub identity_source: String,
}

fn default_search_log_on() -> bool {
    true
}

impl Default for SearchRequest {
    fn default() -> Self {
        Self {
            raw_query: String::new(),
            category_filter: None,
            video_filter: VideoSubFilter::All,
            facets: BTreeMap::new(),
            sort_mode: SortMode::Relevance,
            cursor: None,
            page_size: DEFAULT_PAGE_SIZE,
            tg_user_id: None,
            source_group_id: None,
            bot_profile: BotProfileMode::FullAccess,
            bot_username: String::new(),
            explain: false,
            branch_filter: None,
            minor_filter: false,
            record_search_log: true,
            search_task_id: None,
            entry_kind: String::new(),
            traffic_token: None,
            identity_source: String::new(),
        }
    }
}

impl SearchRequest {
    /// 入口级构造器（U-9）：每一页的 `page_size` 由入口所属展示面决定，散落的裸数字与
    /// 逐字段手写都在这里收口；跳过的字段沿用 [`SearchRequest::default`]。
    ///
    /// 这组构造器**只负责**「哪个入口 → 哪些默认值」（page_size / record_search_log /
    /// entry_kind / identity_source）；入口特有的筛选、排序、游标、任务与令牌仍由调用方
    /// 在返回值上覆写。构造器不吞筛选参数，避免把 sorted/faceted 的路径越收越深。
    fn for_entry(page_size: usize, entry_kind: EntryKind, identity_source: IdentitySource) -> Self {
        Self {
            page_size,
            entry_kind: entry_kind.as_str().to_string(),
            identity_source: identity_source.as_str().to_string(),
            // 翻页/筛选重放不重复进热搜；首屏由调用方按入口语义显式打开。
            record_search_log: false,
            ..Default::default()
        }
    }

    /// Bot 私聊 / 群 / 菜单回调 / 后台模拟入口的请求骨架（`BOT_PAGE_SIZE`）。
    ///
    /// `bot_profile` 与 `bot_username` 来自渠道端点（`ctx.endpoint`），`tg_user_id`
    /// 由调用方给（回调 / 预览允许无用户）。
    pub fn for_bot(
        query: impl Into<String>,
        uid: Option<i64>,
        source_group_id: Option<i64>,
        bot_profile: BotProfileMode,
        bot_username: impl Into<String>,
    ) -> Self {
        Self {
            raw_query: query.into(),
            tg_user_id: uid,
            source_group_id,
            page_size: BOT_PAGE_SIZE,
            bot_profile,
            bot_username: bot_username.into(),
            ..Self::for_entry(
                BOT_PAGE_SIZE,
                EntryKind::BotPrivate,
                IdentitySource::TelegramMessage,
            )
        }
    }

    /// Telegram 内联查询入口（`INLINE_PAGE_SIZE`）；内联不记热搜、不带群归属。
    pub fn for_inline(
        query: impl Into<String>,
        uid: i64,
        bot_profile: BotProfileMode,
        bot_username: impl Into<String>,
    ) -> Self {
        Self {
            raw_query: query.into(),
            tg_user_id: Some(uid),
            bot_profile,
            bot_username: bot_username.into(),
            ..Self::for_entry(
                INLINE_PAGE_SIZE,
                EntryKind::InlineQuery,
                IdentitySource::TelegramInlineQuery,
            )
        }
    }

    /// MiniApp 搜索入口（`MINIAPP_PAGE_SIZE`）。匿名打开（无 initData）时 `uid` 为
    /// `None`，身份来源退化为 `Unknown`（X-11：匿名只读不记账）。
    pub fn for_miniapp(
        query: impl Into<String>,
        uid: Option<i64>,
        bot_profile: BotProfileMode,
        bot_username: impl Into<String>,
    ) -> Self {
        let identity = if uid.is_some() {
            IdentitySource::TelegramInitData
        } else {
            IdentitySource::Unknown
        };
        Self {
            raw_query: query.into(),
            tg_user_id: uid,
            bot_profile,
            bot_username: bot_username.into(),
            explain: true,
            ..Self::for_entry(MINIAPP_PAGE_SIZE, EntryKind::MiniApp, identity)
        }
    }

    /// With `on`, records this request into search_logs (hot-search telemetry).
    /// First-screen searches pass `true`; paging / filter replay / previews pass
    /// `false`. This is the only writer of the `record_search_log` field.
    pub fn with_record_search_log(mut self, on: bool) -> Self {
        self.record_search_log = on;
        self
    }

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

    pub fn facet_value(&self, key: &str) -> Option<&str> {
        self.facets
            .get(key)
            .map(String::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty() && !v.eq_ignore_ascii_case("all"))
    }

    /// Optional posted_at range expressed through generic facets: after/before (unix seconds).
    pub fn time_range_filter(&self) -> (Option<u64>, Option<u64>) {
        let parse = |key: &str| {
            self.facets
                .get(key)
                .and_then(|v| v.trim().parse::<u64>().ok())
        };
        (parse("after"), parse("before"))
    }

    /// Content sub-type facet: `facets["kind"]` = video | photo | audio | file | article | post | sticker.
    pub fn kind_filter(&self) -> Option<DocKind> {
        self.facets.get("kind").and_then(|c| DocKind::from_str_lossy(c))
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
    /// `chat:@username` 解析出的主体 ID（供索引 source_peer_id fast field 剪枝）。
    #[serde(default)]
    pub forced_peer_id: Option<i64>,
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

/// 固定名次关键词排名广告（按购买名次排序，搜索首屏广告块展示）。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RankedAdSlot {
    pub order_id: i64,
    pub rank: i32,
    pub title: String,
    pub target_url: String,
    pub advertiser: String,
    /// 命中的已购关键词（规范化）；用于点击/曝光归因，不等同于用户搜索词。
    #[serde(default)]
    pub keyword_norm: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub query: String,
    pub normalized_query: String,
    pub extracted_codes: Vec<String>,
    pub total_candidates: usize,
    /// 1-based 展示页码（只读展示信息，不作为请求参数）。
    pub page_number: usize,
    pub total_pages: usize,
    pub page_size: usize,
    pub has_next_page: bool,
    /// 下一页版本化游标；`None` 表示没有下一页。
    #[serde(default)]
    pub next_cursor: Option<String>,
    /// 上一页版本化游标；首页为 `None`。
    #[serde(default)]
    pub previous_cursor: Option<String>,
    pub safe_ios_filtered_count: usize,
    pub latency_ms: u64,
    pub top_ad: Option<SponsoredSlot>,
    pub button_sponsor: Option<SponsoredSlot>,
    /// 关键词排名名次广告：来自有效 ad_orders，精确关键词首屏展示。
    #[serde(default)]
    pub ranked_ads: Vec<RankedAdSlot>,
    pub hits: Vec<RankedHit>,
    /// 是否由备份检索管线返回（主链路失败后的降级结果）。
    #[serde(default)]
    pub degraded: bool,
    /// 降级原因（失败类别或备份路径标识）。
    #[serde(default)]
    pub degraded_reason: Option<String>,
}

/// Group bot configuration (anti-flood auto-delete & privacy opt-in) + R-23 modules.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupSettings {
    pub chat_id: i64,
    pub chat_title: String,
    pub chat_username: Option<String>,
    pub owner_tg_uid: i64,
    /// "group" | "channel"（0019）；默认按群组处理。
    #[serde(default)]
    pub chat_type: String,
    /// "all" | "prefix" | "off"
    pub trigger_mode: String,
    pub auto_delete_secs: u32,
    pub allow_public_index: bool,
    pub safe_mode: bool,
    /// 群内搜索开关：关闭后普通文本不触发搜索，欢迎/验证等模块不受影响。
    #[serde(default = "default_true")]
    pub search_enabled: bool,
    /// 关键词长度上限，全角按 2、半角按 1 计。
    #[serde(default = "default_search_max_units")]
    pub search_max_units: u32,
    /// 每人每分钟搜索次数上限（0 = 不限）。
    #[serde(default = "default_search_rate_per_user")]
    pub search_rate_per_user_min: u32,
    /// 每群每分钟搜索次数上限（0 = 不限）。
    #[serde(default = "default_search_rate_per_chat")]
    pub search_rate_per_chat_min: u32,
    /// 群主/管理员豁免长度与限速检查。
    #[serde(default = "default_true")]
    pub admin_exempt: bool,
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
    /// 能力开关字典（cross_promo / boost / group_search / self_promo / ad_top …）。
    #[serde(default)]
    pub capabilities: serde_json::Value,
    /// 机器人当前是否为该群/频道的管理员（由 my_chat_member 更新维护）。
    #[serde(default)]
    pub bot_is_admin: bool,
    /// Bot 管理员权限快照（P0 增量采集；JSON 保存可得权限位）。
    #[serde(default)]
    pub bot_permissions: serde_json::Value,
    /// 采集状态：inactive | active | admin_lost | permission_lost
    #[serde(default)]
    pub collector_state: String,
    #[serde(default)]
    pub collector_verified_at: Option<DateTime<Utc>>,
    /// 是否参与「拉新推送」（后台行内开关）。
    #[serde(default)]
    pub self_promo_enabled: bool,
    /// Timestamps (memory storage fills on upsert; Postgres reads columns).
    #[serde(default)]
    pub created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
}

impl Default for GroupSettings {
    fn default() -> Self {
        Self {
            chat_id: 0,
            chat_title: String::new(),
            chat_username: None,
            owner_tg_uid: 0,
            chat_type: "group".to_string(),
            trigger_mode: "prefix".to_string(),
            auto_delete_secs: 60,
            allow_public_index: false,
            safe_mode: false,
            search_enabled: true,
            search_max_units: default_search_max_units(),
            search_rate_per_user_min: default_search_rate_per_user(),
            search_rate_per_chat_min: default_search_rate_per_chat(),
            admin_exempt: true,
            welcome_config: None,
            captcha_enabled: false,
            shield_words: Vec::new(),
            timed_ads: None,
            menu_config: None,
            capabilities: serde_json::json!({}),
            bot_is_admin: false,
            bot_permissions: serde_json::json!({}),
            collector_state: "inactive".to_string(),
            collector_verified_at: None,
            self_promo_enabled: false,
            created_at: None,
            updated_at: None,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_search_max_units() -> u32 {
    20
}

fn default_search_rate_per_user() -> u32 {
    30
}

fn default_search_rate_per_chat() -> u32 {
    20
}

/// 任务管理：一次用户搜索（Bot / MiniApp）的操作台账。
/// 翻页/筛选只更新同一条，不新建任务。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchTask {
    pub id: i64,
    pub query_token: String,
    /// 统一入口类型（EntryKind::as_str）：bot_private / own_search_group / miniapp / inline_query / deep_link
    #[serde(default)]
    pub entry_kind: String,
    /// 统一流量令牌（若本任务由 traffic_token 深链发起）。
    #[serde(default)]
    pub traffic_token: Option<String>,
    pub bot_id: i64,
    pub bot_username: String,
    pub chat_id: i64,
    pub chat_title: String,
    pub source_group_id: Option<i64>,
    pub tg_user_id: Option<i64>,
    pub user_name: String,
    pub keyword: String,
    #[serde(default)]
    pub filters: serde_json::Value,
    /// running | done | failed
    pub status: String,
    pub result_count: i32,
    pub latency_ms: i64,
    pub message_id: Option<i32>,
    pub revision: i64,
    pub interaction_count: i64,
    pub last_interaction_at: Option<DateTime<Utc>>,
    pub error: String,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
}

/// 搜索任务时间线事件（`traffic_events` 的只读投影，供任务队列 UI 展示；不再单独建表写入）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchTaskEvent {
    pub id: i64,
    pub task_id: i64,
    pub kind: String,
    #[serde(default)]
    pub payload: serde_json::Value,
    pub created_at: Option<DateTime<Utc>>,
}

/// 通用出站任务：延迟删除消息、后续欢迎清理/验证提醒/定时消息共用。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotJob {
    pub id: i64,
    pub bot_username: String,
    pub chat_id: i64,
    pub job_kind: String,
    pub dedupe_key: Option<String>,
    pub search_task_id: Option<i64>,
    #[serde(default)]
    pub payload: serde_json::Value,
    pub run_at: DateTime<Utc>,
    /// queued | processing | done | failed
    pub state: String,
    pub attempts: i32,
    pub lease_owner: Option<String>,
    pub lease_until: Option<DateTime<Utc>>,
    pub last_error: String,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
}

impl Default for BotJob {
    fn default() -> Self {
        Self {
            id: 0,
            bot_username: String::new(),
            chat_id: 0,
            job_kind: String::new(),
            dedupe_key: None,
            search_task_id: None,
            payload: serde_json::json!({}),
            run_at: Utc::now(),
            state: "queued".to_string(),
            attempts: 0,
            lease_owner: None,
            lease_until: None,
            last_error: String::new(),
            created_at: None,
            updated_at: None,
            finished_at: None,
        }
    }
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
    /// 订单预付费投放影子：不按千次扣钱包，只统计展示/点击用于竞价与审计。
    #[serde(default)]
    pub prepaid: bool,
    /// 来源订单（ad_orders.id）；官方直投/种子广告为 None。
    #[serde(default)]
    pub order_id: Option<i64>,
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
    /// 调度角色池：resident / similar / listener / executor / executor_reserved。
    /// 空值按历史默认（resident + similar）处理。
    #[serde(default = "default_crawler_roles")]
    pub roles: Vec<String>,
    /// 任务完成后的主动冷却截止时间（flood_wait_until 另算，高优先级交互可越过主动冷却但不越过 flood wait）。
    #[serde(default)]
    pub cooldown_until: Option<DateTime<Utc>>,
}

pub fn default_crawler_roles() -> Vec<String> {
    vec!["resident".to_string(), "similar".to_string()]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrawlTask {
    pub target: String,
    /// 来源身份（类型化；持久化列仍是 source TEXT，兼容历史来源字符串）。
    pub source: CrawlSource,
    pub priority: i32,
    pub submitted_by: Option<i64>,
    /// shallow（首屏浅收录 G）| full（全量历史收录 F）
    #[serde(default = "default_crawl_stage")]
    pub stage: String,
    /// 来源元数据：归因关键词 / 具体渠道 / 候选记录 id。
    #[serde(default)]
    pub meta: CrawlMeta,
}

fn default_crawl_stage() -> String {
    "shallow".to_string()
}

/// 一条已领取采集任务的租约（跨节点共享）：任务 id + 持有节点 + 到期时间 + 领取次数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskLease {
    pub task_id: i64,
    pub owner_node: String,
    #[serde(default)]
    pub lease_until: Option<DateTime<Utc>>,
    #[serde(default)]
    pub attempts: u32,
}

impl TaskLease {
    /// 仅用于回写/API 场景：只有任务 id + 持有节点参与围栏判断。
    pub fn owned(task_id: i64, owner_node: impl Into<String>) -> Self {
        Self {
            task_id,
            owner_node: owner_node.into(),
            lease_until: None,
            attempts: 0,
        }
    }
    pub fn is_active(&self, now: DateTime<Utc>) -> bool {
        self.lease_until.is_some_and(|t| t > now)
    }
}

/// 跨节点共享的限速 / 冷却预算（D03）：
/// 账号独占租约、主动冷却、Telegram flood wait、按日配额计数都放这一种结构，
/// Postgres / Redis（生产）或 MemoryStorage（测试）共享；节点不各自维护独立计数器。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct RateLimitBudget {
    pub key: String,
    /// 当前租约持有者（节点 id）
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub lease_until: Option<DateTime<Utc>>,
    /// healthy | flood_wait | banned | disabled
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub cooldown_until: Option<DateTime<Utc>>,
    #[serde(default)]
    pub flood_wait_until: Option<DateTime<Utc>>,
    /// 日计数窗口（如 similar 每日调用次数）
    #[serde(default)]
    pub window_day: Option<NaiveDate>,
    #[serde(default)]
    pub window_count: i32,
    /// 最近一次成功使用时间（similar 调用间距等）
    #[serde(default)]
    pub last_used_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
}

impl RateLimitBudget {
    pub fn lease_free(&self, now: DateTime<Utc>) -> bool {
        self.lease_until.is_none_or(|until| until <= now)
    }
    pub fn in_flood_wait(&self, now: DateTime<Utc>) -> bool {
        self.status.eq_ignore_ascii_case("flood_wait")
            && self.flood_wait_until.is_none_or(|until| until > now)
    }
    pub fn in_cooldown(&self, now: DateTime<Utc>) -> bool {
        self.cooldown_until.is_some_and(|until| until > now)
    }
}

/// 采集检查点：`newest_cursor` 用于增量刷新（只抓更新的内容），
/// `oldest_cursor` 记录历史回填已到达的最小 message id（用于断点续采与审计）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CrawlCheckpoint {
    pub subject_key: String,
    #[serde(default)]
    pub newest_cursor: i64,
    #[serde(default)]
    pub oldest_cursor: i64,
    pub updated_at: Option<DateTime<Utc>>,
    /// RI-03：尚未回填完成的缺失消息区间（有序、互不重叠）。
    #[serde(default)]
    pub pending_gaps: Vec<crate::incremental_sync::CrawlGap>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerPreviewCard {
    pub peer: TgPeer,
    pub top_documents: Vec<IndexedDocument>,
    pub similar_peers: Vec<TgPeer>,
}

/// 词法发布锁的稳定键（跨节点共享；本地 writer 锁只是进程内快路径）。
pub const PUBLISH_LOCK_KEY_LEXICAL: &str = "sousou_lexical:publish";
/// 采集→可搜阶段指标快照在 `app_settings` 里的持久化键。
pub const INGEST_METRICS_SETTING_KEY: &str = "ingest_publish_metrics";
pub const RECENT_TIME_TO_SEARCH_CAP: usize = 512;
pub const RECENT_PUBLISH_RUN_CAP: usize = 20;

/// 跨节点发布租约。`fence` 每次获取递增，用于后续共享 catalog 的写入围栏。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublishLock {
    pub lock_key: String,
    pub owner: String,
    pub fence: i64,
    pub acquired_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// 一次发布尝试（准备 → 已发布 / 失败）的摘要，用于后台发布状态与失败定位。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PublishRunSummary {
    pub publish_id: String,
    pub owner_node: String,
    pub index_name: String,
    /// preparing | published | failed
    pub status: String,
    #[serde(default)]
    pub generation: u64,
    #[serde(default)]
    pub doc_count: u64,
    #[serde(default)]
    pub batch_docs: usize,
    #[serde(default)]
    pub stored_docs: usize,
    #[serde(default)]
    pub hidden_docs: usize,
    #[serde(default)]
    pub searchable_docs: usize,
    #[serde(default)]
    pub failed_docs: usize,
    #[serde(default)]
    pub checkpoint_key: Option<String>,
    #[serde(default)]
    pub started_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub finished_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub time_to_search_max_ms: Option<u64>,
    #[serde(default)]
    pub error: Option<String>,
    /// D04 入库处理阶段（DocProcessor）事实计数。
    #[serde(default)]
    pub processor: DocProcessMetrics,
}

/// D04 入库处理阶段指标：事实抽取 / 门禁 / 标注 / 索引决策的计数（按发布提交累加）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct DocProcessMetrics {
    #[serde(default)]
    pub docs_processed: u64,
    #[serde(default)]
    pub docs_annotated: u64,
    #[serde(default)]
    pub annotations_produced: u64,
    #[serde(default)]
    pub docs_duplicate: u64,
    #[serde(default)]
    pub safety_flagged: u64,
    #[serde(default)]
    pub hidden_gate: u64,
    #[serde(default)]
    pub hidden_safety: u64,
    #[serde(default)]
    pub hidden_cross_posted: u64,
    #[serde(default)]
    pub lexical_docs: u64,
    #[serde(default)]
    pub hybrid_docs: u64,
    #[serde(default)]
    pub process_ms_sum: u64,
    #[serde(default)]
    pub process_ms_max: u64,
}

impl DocProcessMetrics {
    pub fn accumulate(&mut self, other: &Self) {
        self.docs_processed = self.docs_processed.saturating_add(other.docs_processed);
        self.docs_annotated = self.docs_annotated.saturating_add(other.docs_annotated);
        self.annotations_produced = self
            .annotations_produced
            .saturating_add(other.annotations_produced);
        self.docs_duplicate = self.docs_duplicate.saturating_add(other.docs_duplicate);
        self.safety_flagged = self.safety_flagged.saturating_add(other.safety_flagged);
        self.hidden_gate = self.hidden_gate.saturating_add(other.hidden_gate);
        self.hidden_safety = self.hidden_safety.saturating_add(other.hidden_safety);
        self.hidden_cross_posted = self
            .hidden_cross_posted
            .saturating_add(other.hidden_cross_posted);
        self.lexical_docs = self.lexical_docs.saturating_add(other.lexical_docs);
        self.hybrid_docs = self.hybrid_docs.saturating_add(other.hybrid_docs);
        self.process_ms_sum = self.process_ms_sum.saturating_add(other.process_ms_sum);
        self.process_ms_max = self.process_ms_max.max(other.process_ms_max);
    }
}

/// 采集→入库→可搜的阶段聚合指标。字段不是总量估算，而是每次发布提交时累加的事实计数。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct IngestMetrics {
    #[serde(default)]
    pub batches: u64,
    #[serde(default)]
    pub docs_received: u64,
    #[serde(default)]
    pub docs_stored: u64,
    #[serde(default)]
    pub docs_hidden: u64,
    #[serde(default)]
    pub docs_searchable: u64,
    #[serde(default)]
    pub docs_failed: u64,
    #[serde(default)]
    pub failed_batches: u64,
    #[serde(default)]
    pub pending_batches: u64,
    #[serde(default)]
    pub last_generation: u64,
    #[serde(default)]
    pub last_publish_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_publish_owner: String,
    #[serde(default)]
    pub last_publish_id: String,
    #[serde(default)]
    pub last_publish_error: String,
    #[serde(default)]
    pub last_time_to_search_ms: Option<u64>,
    #[serde(default)]
    pub time_to_search_sum_ms: u64,
    #[serde(default)]
    pub time_to_search_count: u64,
    #[serde(default)]
    pub time_to_search_max_ms: u64,
    /// 最近样本（按到达/发布顺序追加；用于后台均值与 P95，超限只淘汰最旧）。
    #[serde(default)]
    pub recent_time_to_search_ms: Vec<u64>,
    /// 最近发布记录（最多 20 条，足够面板定位最近一次失败/生成世代）。
    #[serde(default)]
    pub recent_publishes: Vec<PublishRunSummary>,
    /// D04 入库处理阶段（DocProcessor）累计指标。
    #[serde(default)]
    pub processor: DocProcessMetrics,
}

impl IngestMetrics {
    pub fn average_time_to_search_ms(&self) -> Option<f64> {
        if self.time_to_search_count == 0 {
            None
        } else {
            Some(self.time_to_search_sum_ms as f64 / self.time_to_search_count as f64)
        }
    }

    pub fn p95_time_to_search_ms(&self) -> Option<u64> {
        if self.recent_time_to_search_ms.is_empty() {
            return None;
        }
        let mut samples = self.recent_time_to_search_ms.clone();
        samples.sort_unstable();
        let idx = ((samples.len() as f64 * 0.95).ceil() as usize)
            .saturating_sub(1)
            .min(samples.len() - 1);
        samples.get(idx).copied()
    }

    pub fn record_begin(&mut self, run: &PublishRunSummary) {
        if self.recent_publishes.iter().any(|r| r.publish_id == run.publish_id) {
            return;
        }
        self.recent_publishes.insert(0, run.clone());
        if self.recent_publishes.len() > RECENT_PUBLISH_RUN_CAP {
            self.recent_publishes.truncate(RECENT_PUBLISH_RUN_CAP);
        }
        self.pending_batches = self.pending_batches.saturating_add(1);
    }

    /// 发布提交与 checkpoint 在同一事务内调用；重复提交同一 publish_id 是幂等的。
    pub fn record_finalize(&mut self, run: &PublishRunSummary, samples_ms: &[u64]) {
        if self
            .recent_publishes
            .iter()
            .any(|r| r.publish_id == run.publish_id && matches!(r.status.as_str(), "published" | "failed"))
        {
            return;
        }
        let existing_pos = self
            .recent_publishes
            .iter()
            .position(|r| r.publish_id == run.publish_id);
        let was_preparing = existing_pos
            .and_then(|i| self.recent_publishes.get(i))
            .is_some_and(|r| r.status == "preparing");
        if was_preparing {
            self.pending_batches = self.pending_batches.saturating_sub(1);
        }
        let batch_max = samples_ms.iter().copied().max().or(run.time_to_search_max_ms);
        let mut stored_run = run.clone();
        if stored_run.time_to_search_max_ms.is_none() {
            stored_run.time_to_search_max_ms = batch_max;
        }
        match existing_pos {
            Some(pos) => self.recent_publishes[pos] = stored_run,
            None => {
                self.recent_publishes.insert(0, stored_run);
                if self.recent_publishes.len() > RECENT_PUBLISH_RUN_CAP {
                    self.recent_publishes.truncate(RECENT_PUBLISH_RUN_CAP);
                }
            }
        }

        self.batches = self.batches.saturating_add(1);
        self.docs_received = self
            .docs_received
            .saturating_add((run.stored_docs + run.failed_docs) as u64);
        self.docs_stored = self.docs_stored.saturating_add(run.stored_docs as u64);
        self.docs_hidden = self.docs_hidden.saturating_add(run.hidden_docs as u64);
        self.docs_searchable = self.docs_searchable.saturating_add(run.searchable_docs as u64);
        self.docs_failed = self.docs_failed.saturating_add(run.failed_docs as u64);
        self.processor.accumulate(&run.processor);
        if run.generation > 0 {
            self.last_generation = run.generation;
        }
        self.last_publish_at = run.finished_at.or(Some(Utc::now()));
        self.last_publish_owner = run.owner_node.clone();
        self.last_publish_id = run.publish_id.clone();
        self.last_publish_error = run.error.clone().unwrap_or_default();
        if let Some(max_sample) = batch_max {
            self.last_time_to_search_ms = Some(max_sample);
            self.time_to_search_max_ms = self.time_to_search_max_ms.max(max_sample);
        }
        for &sample in samples_ms {
            self.time_to_search_sum_ms = self.time_to_search_sum_ms.saturating_add(sample);
            self.time_to_search_count = self.time_to_search_count.saturating_add(1);
            self.recent_time_to_search_ms.push(sample);
        }
        if self.recent_time_to_search_ms.len() > RECENT_TIME_TO_SEARCH_CAP {
            let drop_n = self.recent_time_to_search_ms.len() - RECENT_TIME_TO_SEARCH_CAP;
            self.recent_time_to_search_ms.drain(0..drop_n);
        }
    }

    pub fn record_failure(&mut self, publish_id: &str, error: &str) {
        let pos = self
            .recent_publishes
            .iter()
            .position(|r| r.publish_id == publish_id);
        if let Some(pos) = pos {
            if matches!(self.recent_publishes[pos].status.as_str(), "published" | "failed") {
                return;
            }
            let was_preparing = self.recent_publishes[pos].status == "preparing";
            let batch_docs = self.recent_publishes[pos].batch_docs as u64;
            if was_preparing {
                self.pending_batches = self.pending_batches.saturating_sub(1);
            }
            self.recent_publishes[pos].status = "failed".to_string();
            self.recent_publishes[pos].error = Some(error.to_string());
            self.recent_publishes[pos].finished_at = Some(Utc::now());
            self.failed_batches = self.failed_batches.saturating_add(1);
            self.docs_received = self.docs_received.saturating_add(batch_docs);
            self.docs_failed = self.docs_failed.saturating_add(batch_docs);
        } else {
            // 没有 begin 记录的孤立失败（例如锁获取前失败）只记失败计数。
            self.failed_batches = self.failed_batches.saturating_add(1);
        }
        self.last_publish_error = error.to_string();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct SideEffectMetrics {
    pub queued: usize,
    pub processing: usize,
    pub done: usize,
    pub failed: usize,
    /// 已发生重试的作业数（attempts > 1）。
    pub retried: usize,
    pub last_error: String,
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
    /// 采集任务终态计数（来自 crawl 队列 / crawl_submissions）。
    #[serde(default)]
    pub crawl_indexed: usize,
    /// RI-02：共享适配器健康状态（source / fetch 等统一键）。
    #[serde(default)]
    pub adapter_health: Vec<crate::adapter_health::AdapterHealth>,
    #[serde(default)]
    pub crawl_rejected: usize,
    #[serde(default)]
    pub crawl_failed: usize,
    /// 当前仍被占用的发布锁（无锁时为 None）。
    #[serde(default)]
    pub active_publish_lock: Option<PublishLock>,
    /// 到达 → 入库 → 可搜的阶段转化与 time-to-search 聚合。
    #[serde(default)]
    pub ingest: IngestMetrics,
    /// 搜索副作用持久化队列状态（E02：重副作用延后执行、失败可观测）。
    #[serde(default)]
    pub side_effect: SideEffectMetrics,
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
    /// 来源对象引用（群 ID / 好友 uid / 任务名 / bot username 等），用于聚合与审计。
    #[serde(default)]
    pub source_ref: String,
    /// 收益归属自然日（北京时间）；仅收益类流水填写。
    #[serde(default)]
    pub earning_day: Option<NaiveDate>,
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

/// 充值订单的全量汇总（不随分页/limit 截断失真）。
///
/// 后台「订单详情」页原来对 `limit=500` 的列表在浏览器里 `filter/reduce` 算 4 个 tile，
/// 订单超过 500 笔就会少算。改为后端全量聚合：`total` 全部订单数、`pending` 待支付数、
/// `paid` 已支付数、`paid_cents` 已支付订单的实收合计（单位分）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PaymentOrdersSummary {
    pub total: i64,
    pub pending: i64,
    pub paid: i64,
    pub paid_cents: i64,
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
    /// report | risk_warning
    #[serde(default)]
    pub event_type: String,
    /// 处置页面展示/筛选用的快照（渠道、来源、类型、内容、分类等）。
    #[serde(default)]
    pub snapshot: serde_json::Value,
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
    /// Manual category override (`tg_peers.category_id`).
    #[serde(default)]
    pub category_id: Option<i64>,
    /// 收录分类（内容分类 `tg_peers.hot_category_id`）。
    #[serde(default)]
    pub hot_category_id: Option<i64>,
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

/// 收录审核记录（唯一审核事实源）：来源可以是用户提交、自动发现、关键词/第三方、雪球、导入。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AdmissionReview {
    #[serde(default)]
    pub id: i64,
    pub chat_id: i64,
    #[serde(default)]
    pub chat_username: Option<String>,
    #[serde(default)]
    pub chat_title: String,
    /// channel | group
    #[serde(default)]
    pub kind: String,
    /// user_submit | auto_discover | keyword | third_party | snowball | import
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub submitted_by: i64,
    #[serde(default)]
    pub member_count: i32,
    /// 提交/审核时机器人是否仍为管理员（用户提交前置条件）。
    #[serde(default)]
    pub bot_admin: bool,
    /// pending_review | pending_rating | approved | rejected | human_rejected | down
    #[serde(default)]
    pub flow_status: String,
    /// 评级：空串 / G / F / E / D
    #[serde(default)]
    pub tier: String,
    #[serde(default)]
    pub tier_since: Option<DateTime<Utc>>,
    #[serde(default)]
    pub review_note: String,
    #[serde(default)]
    pub reviewed_by: Option<i64>,
    #[serde(default)]
    pub reviewed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub created_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
    /// 渠道：提交/发现该资源的 Bot 用户名（无 @）。
    #[serde(default)]
    pub source_bot_username: String,
    /// AI 初筛结果（语言/赌博/诈骗/违法/成人/未成年风险/理由/模型/结论）。
    #[serde(default)]
    pub ai_result: serde_json::Value,
    /// 人工审核结果（与 ai_result 同结构，人工可改）。
    #[serde(default)]
    pub human_result: serde_json::Value,
    /// 审核时快照（TGCred / 质量 / 分类 / 人数等）。
    #[serde(default)]
    pub snapshot: serde_json::Value,
}

/// 用户封禁状态（后台用户列表操作）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UserBan {
    pub tg_user_id: i64,
    pub active: bool,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub banned_by: String,
    #[serde(default)]
    pub banned_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
}

/// 逐日指标（审核队列按天展示）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PeerDayStats {
    pub day: chrono::NaiveDate,
    pub posts: i64,
    pub views: i64,
    pub forwards: i64,
    pub replies: i64,
    pub searches: i64,
}

/// 3 天观察窗口内的采集指标（审核队列「质量/活跃」列）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PeerWindowStats {
    pub peer_id: i64,
    pub posts: i64,
    pub views: i64,
    pub forwards: i64,
    pub replies: i64,
    pub searches: i64,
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
    /// 待投放确认的外部广告订单（`dispatching`）：审核已过，等人工确认已发出。
    #[serde(default)]
    pub pending_ad_dispatch: i64,
    /// 投放异常（`delivery_issue`）：需要人工介入（重试投放或退款）。
    #[serde(default)]
    pub ad_delivery_issues: i64,
}

/// 控制中心「今日核心指标」日序列（北京时间自然日，含今天，按日期升序、连续、缺失补零）。
///
/// 一个结构承载「搜索 + 资金」的逐日事实：控制台用它算今日值、环比昨日与近 7 天
/// sparkline。只读现算（`search_logs` / `wallet_transactions`），不新建表、不落快照。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ConsoleDailyStat {
    /// YYYY-MM-DD（北京时间自然日）
    pub day: String,
    pub searches: i64,
    /// 当天有搜索记录的去重 tg_user_id 数
    pub search_users: i64,
    pub zero_results: i64,
    pub avg_latency_ms: f64,
    /// 当天搜索耗时的 P95（毫秒）；当天无搜索时为 0。
    pub p95_latency_ms: f64,
    /// 当天广告消耗（tx_kind='ad_spend' 的 -amount_cents 合计，单位分）
    pub ad_spend_cents: i64,
    /// 当天充值入账（tx_kind='usdt_deposit'，单位分）
    pub recharged_cents: i64,
    /// 当天首次出现搜索记录的用户数（按全历史首次搜索日期归属）
    pub new_users: i64,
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

/// 内容分类（热搜管理）：编排资产，顺序固定，可人工新增/停用。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HotCategory {
    pub id: i64,
    pub slug: String,
    pub emoji: String,
    pub name: String,
    pub keywords: Vec<String>,
    pub sort: i32,
    pub enabled: bool,
}

/// 热搜词的运营覆盖：归类、启停与人工排序。
/// 默认按自然热度；`sort > 0` 时人工排序优先。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotKeywordMeta {
    pub keyword: String,
    pub category_id: Option<i64>,
    pub enabled: bool,
    /// 手动排序（越小越靠前；0 表示未编排，按热度）。
    pub sort: i32,
}

impl Default for HotKeywordMeta {
    fn default() -> Self {
        Self { keyword: String::new(), category_id: None, enabled: true, sort: 0 }
    }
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
    /// 来源类型（keyword_collect / search_group / third_party_bot / snowball_message / similar_channels …）
    pub source: CrawlSource,
    /// 具体采集渠道标识（搜索 Bot / 搜索群 / 搜索引擎名 / 上游主体），展示与排障用
    #[serde(default)]
    pub provider: String,
    pub username: String,
    pub title: String,
    pub member_count: i32,
    /// channel | group | bot
    pub kind: String,
    /// pending | queued | harvested | skipped
    pub harvest_state: String,
    pub discovered_at: Option<DateTime<Utc>>,
}

impl DiscoveryLink {
    /// 统一候选构造：所有适配器只产出这一种候选结构。
    pub fn candidate(
        keyword: impl Into<String>,
        source: CrawlSource,
        provider: impl Into<String>,
        username: impl Into<String>,
        title: impl Into<String>,
        member_count: i32,
        kind: impl Into<String>,
    ) -> Self {
        let username = username.into();
        let raw_username = username.trim().trim_start_matches('@');
        // 公开用户名大小写不敏感；私密邀请 hash 大小写敏感，不能一并 lower。
        let normalized_username = if let Some(hash) = raw_username.strip_prefix('+') {
            format!("+{hash}")
        } else {
            raw_username.to_ascii_lowercase()
        };
        let kind = kind.into();
        Self {
            id: 0,
            keyword: keyword.into(),
            source,
            provider: provider.into(),
            username: normalized_username,
            title: title.into(),
            member_count,
            kind: if kind.trim().is_empty() { "channel".to_string() } else { kind },
            harvest_state: "pending".to_string(),
            discovered_at: None,
        }
    }

    /// 频道候选简写：`member_count = 0`、`kind = "channel"`。
    ///
    /// 来源适配器（关键词 / 搜索群 / 第三方 Bot / 相似频道 / 雪球）此刻只知道公开用户名，
    /// 成员数与类型都要等抓取后才确定，因此统一走这里，不再各写一遍 `0, "channel"`。
    pub fn channel_candidate(
        keyword: impl Into<String>,
        source: CrawlSource,
        provider: impl Into<String>,
        username: impl Into<String>,
        title: impl Into<String>,
    ) -> Self {
        Self::candidate(keyword, source, provider, username, title, 0, "channel")
    }

    /// 候选转采集目标：公开用户名 → @username；私密邀请 → https://t.me/+hash。
    pub fn crawl_target(&self) -> String {
        let u = self.username.trim();
        if let Some(hash) = u.strip_prefix('+') {
            format!("https://t.me/+{hash}")
        } else {
            format!("@{}", u.trim_start_matches('@'))
        }
    }

    /// 候选转统一采集任务（保留来源 + 关键词 / 渠道 / 候选 id 元数据）。
    pub fn to_crawl_task(&self, priority: i32) -> CrawlTask {
        CrawlTask {
            target: self.crawl_target(),
            source: self.source.clone(),
            priority,
            submitted_by: None,
            stage: "shallow".to_string(),
            meta: CrawlMeta {
                keyword: (!self.keyword.trim().is_empty()).then(|| self.keyword.clone()),
                provider: (!self.provider.trim().is_empty()).then(|| self.provider.clone()),
                discovery_link_id: (self.id > 0).then_some(self.id),
            },
        }
    }
}


// ---------------------------------------------------------------------------
// P3: federation snapshots, collector nodes, menu orchestration, rankings
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CollectorNode {
    pub node_id: String,
    pub capabilities: Vec<String>,
    pub last_heartbeat: Option<DateTime<Utc>>,
}

/// A bot/web menu tree node (编排层): parent_id = None 表示根菜单，slot = 行，sort = 行内顺序。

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

/// 榜单条目：可手工创建与排序；`score` 预留给后续算法计算（快照/排序权重）。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RankingEntry {
    pub id: i64,
    pub def_key: String,
    pub target: String,
    pub title: String,
    pub kind: String,
    pub sort: i32,
    pub pinned: bool,
    pub hidden: bool,
    pub score: f64,
    pub meta: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RankingSnapshot {
    pub rank_key: String,
    pub computed_at: Option<DateTime<Utc>>,
    pub items: serde_json::Value,
}

// ---------------------------------------------------------------------------
// 热搜词时间窗（Bot / Miniapp 共用）
// ---------------------------------------------------------------------------

/// 热搜词时间窗：今天 / 近三天 / 近七天 / 近一月 / 近三月。
/// 边界按 Asia/Shanghai (UTC+8) 的本地自然日计算。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotWindow {
    Today,
    Yesterday,
    ThreeDays,
    SevenDays,
    Month,
    ThreeMonths,
}

impl HotWindow {
    pub const ALL: [HotWindow; 5] = [
        Self::Today,
        Self::ThreeDays,
        Self::SevenDays,
        Self::Month,
        Self::ThreeMonths,
    ];
    /// 默认时间窗：近三天。
    pub const DEFAULT: HotWindow = Self::ThreeDays;

    pub fn code(self) -> &'static str {
        match self {
            Self::Today => "today",
            Self::Yesterday => "yesterday",
            Self::ThreeDays => "3d",
            Self::SevenDays => "7d",
            Self::Month => "month",
            Self::ThreeMonths => "3m",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Today => "今天",
            Self::Yesterday => "昨天",
            Self::ThreeDays => "近三天",
            Self::SevenDays => "近七天",
            Self::Month => "近一月",
            Self::ThreeMonths => "近三月",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code.trim().to_ascii_lowercase().as_str() {
            "today" | "day" | "1d" | "1" => Some(Self::Today),
            "yesterday" | "prev_day" | "2" => Some(Self::Yesterday),
            "3d" | "three_days" | "three" | "3" => Some(Self::ThreeDays),
            "7d" | "seven_days" | "seven" | "week" | "7" => Some(Self::SevenDays),
            "month" | "monthly" | "30d" | "30" => Some(Self::Month),
            "3m" | "three_months" | "quarter" | "90d" | "90" => Some(Self::ThreeMonths),
            _ => None,
        }
    }

    /// 兼容旧接口 `?days=N`。
    pub fn from_legacy_days(days: i64) -> Self {
        if days <= 1 {
            Self::Today
        } else if days <= 3 {
            Self::ThreeDays
        } else if days <= 7 {
            Self::SevenDays
        } else if days <= 31 {
            Self::Month
        } else {
            Self::ThreeMonths
        }
    }

    pub fn days_span(self) -> i64 {
        match self {
            Self::Today | Self::Yesterday => 1,
            Self::ThreeDays => 3,
            Self::SevenDays => 7,
            Self::Month => 30,
            Self::ThreeMonths => 90,
        }
    }

    /// 当前时间窗 `[from, to)`（UTC）。
    pub fn range(self, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
        let offset = shanghai_offset();
        let local = now.with_timezone(&offset);
        let today_start = local_midnight_utc(&offset, local.date_naive());
        let day = Duration::days(1);
        match self {
            Self::Today => (today_start, today_start + day),
            Self::Yesterday => (today_start - day, today_start),
            Self::ThreeDays => (today_start - Duration::days(2), today_start + day),
            Self::SevenDays => (today_start - Duration::days(6), today_start + day),
            Self::Month => {
                let first = add_months(local.date_naive(), 0);
                let next = add_months(first, 1);
                (
                    local_midnight_utc(&offset, first),
                    local_midnight_utc(&offset, next),
                )
            }
            Self::ThreeMonths => {
                // 含本月在内的最近三个自然月
                let first = add_months(local.date_naive(), -2);
                let next = add_months(local.date_naive(), 1);
                (
                    local_midnight_utc(&offset, first),
                    local_midnight_utc(&offset, next),
                )
            }
        }
    }

    /// 紧邻当前窗口之前的等长窗口，用来计算「升 / 新 / 热」趋势标记。
    pub fn previous_range(self, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
        let (from, to) = self.range(now);
        match self {
            Self::Month | Self::ThreeMonths => {
                let offset = shanghai_offset();
                let local_from = from.with_timezone(&offset);
                let back = if self == Self::Month { -1 } else { -3 };
                let prev_first = add_months(local_from.date_naive(), back);
                (local_midnight_utc(&offset, prev_first), from)
            }
            _ => {
                let span = to - from;
                (from - span, from)
            }
        }
    }
}

/// 以 `date` 所在月份为基准平移 `delta` 个月，返回该月 1 日。
fn add_months(date: NaiveDate, delta: i32) -> NaiveDate {
    let total = date.year() * 12 + (date.month() as i32 - 1) + delta;
    let year = total.div_euclid(12);
    let month = total.rem_euclid(12) as u32 + 1;
    NaiveDate::from_ymd_opt(year, month, 1).expect("valid month")
}

fn shanghai_offset() -> FixedOffset {
    crate::earning::beijing_tz()
}

fn local_midnight_utc(offset: &FixedOffset, date: NaiveDate) -> DateTime<Utc> {
    offset
        .from_local_datetime(&date.and_hms_opt(0, 0, 0).expect("valid midnight"))
        .single()
        .expect("unambiguous local midnight")
        .with_timezone(&Utc)
}

/// 一条带趋势标记的热搜词。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HotKeywordRow {
    pub keyword: String,
    pub count: i64,
    /// `new`（上期没有）/ `up`（比上期增长）/ `hot`（高位持平）/ None
    pub trend: Option<String>,
    /// 成人/NSFW 信号（由调用方按需填充），Miniapp「18+ 成人热点」开关据此筛选。
    #[serde(default)]
    pub adult: bool,
}

/// 用上一时间窗的数据给当前热搜词打趋势标记。
pub fn compute_hot_trends(
    current: Vec<(String, i64)>,
    previous: &[(String, i64)],
) -> Vec<HotKeywordRow> {
    let prev: HashMap<&str, i64> = previous.iter().map(|(k, n)| (k.as_str(), *n)).collect();
    current
        .into_iter()
        .map(|(keyword, count)| {
            let before = prev.get(keyword.as_str()).copied().unwrap_or(0);
            let trend = if before == 0 {
                Some("new".to_string())
            } else if count > before {
                Some("up".to_string())
            } else if count >= 3 {
                Some("hot".to_string())
            } else {
                None
            };
            HotKeywordRow { keyword, count, trend, adult: false }
        })
        .collect()
}

/// SubjectCollector（Bot 管理员增量采集状态）：从 GroupSettings 投影的领域对象。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SubjectCollector {
    pub chat_id: i64,
    pub bot_username: String,
    pub is_admin: bool,
    pub admin_permissions: serde_json::Value,
    /// inactive | active | admin_lost | permission_lost
    pub collector_state: String,
    pub last_verified_at: Option<DateTime<Utc>>,
}

impl SubjectCollector {
    pub const INACTIVE: &'static str = "inactive";
    pub const ACTIVE: &'static str = "active";
    pub const ADMIN_LOST: &'static str = "admin_lost";
    pub const PERMISSION_LOST: &'static str = "permission_lost";

    pub fn from_settings(chat_id: i64, bot_username: &str, gs: &GroupSettings) -> Self {
        Self {
            chat_id,
            bot_username: bot_username.to_string(),
            is_admin: gs.bot_is_admin,
            admin_permissions: gs.bot_permissions.clone(),
            collector_state: if gs.collector_state.trim().is_empty() {
                Self::INACTIVE.to_string()
            } else {
                gs.collector_state.trim().to_string()
            },
            last_verified_at: gs.collector_verified_at,
        }
    }
    pub fn can_collect(&self) -> bool {
        self.is_admin && self.collector_state == Self::ACTIVE
    }
    /// 是否允许主体增量采集：Bot 是管理员 + 主体已全量收录（F/E/D）+ 未标记失权。
    /// `inactive` 表示“尚未到 F 或等待激活”，一旦主体已是 F 即可采集（由采集管线回写 active）。
    pub fn can_collect_subject(&self, peer: &TgPeer) -> bool {
        self.is_admin
            && peer.is_full_collected()
            && self.collector_state != Self::ADMIN_LOST
            && self.collector_state != Self::PERMISSION_LOST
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

#[cfg(test)]
mod hot_window_tests {
    use super::*;

    #[test]
    fn window_codes_labels_and_legacy_days_roundtrip() {
        assert_eq!(HotWindow::ALL.len(), 5);
        for w in HotWindow::ALL {
            assert_eq!(HotWindow::from_code(w.code()), Some(w));
            assert!(!w.label().is_empty());
        }
        assert_eq!(HotWindow::from_code("3D"), Some(HotWindow::ThreeDays));
        assert_eq!(HotWindow::from_code("unknown"), None);
        let labels: Vec<&str> = HotWindow::ALL.iter().map(|w| w.label()).collect();
        assert_eq!(labels, vec!["今天", "近三天", "近七天", "近一月", "近三月"]);
        assert_eq!(HotWindow::from_code("3m"), Some(HotWindow::ThreeMonths));
        assert_eq!(HotWindow::from_legacy_days(1), HotWindow::Today);
        assert_eq!(HotWindow::from_legacy_days(7), HotWindow::SevenDays);
        assert_eq!(HotWindow::from_legacy_days(90), HotWindow::ThreeMonths);
        assert_eq!(HotWindow::DEFAULT, HotWindow::ThreeDays);
    }

    #[test]
    fn ranges_use_shanghai_midnight_and_are_contiguous() {
        // 2026-12-15 03:00 UTC == 2026-12-15 11:00 Asia/Shanghai
        let now = DateTime::parse_from_rfc3339("2026-12-15T03:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let (today_from, today_to) = HotWindow::Today.range(now);
        assert_eq!(today_from.to_rfc3339(), "2026-12-14T16:00:00+00:00");
        assert_eq!(today_to.to_rfc3339(), "2026-12-15T16:00:00+00:00");

        let (y_from, y_to) = HotWindow::Yesterday.range(now);
        assert_eq!(y_to, today_from);
        assert_eq!((y_to - y_from).num_hours(), 24);

        let (d3_from, d3_to) = HotWindow::ThreeDays.range(now);
        assert_eq!(d3_to, today_to);
        assert_eq!((d3_to - d3_from).num_hours(), 72);

        let (d7_from, d7_to) = HotWindow::SevenDays.range(now);
        assert_eq!((d7_to - d7_from).num_hours(), 24 * 7);
        assert!(d7_from < d3_from);

        let (m_from, m_to) = HotWindow::Month.range(now);
        assert_eq!(m_from.to_rfc3339(), "2026-11-30T16:00:00+00:00");
        assert_eq!(m_to.to_rfc3339(), "2026-12-31T16:00:00+00:00");

        // Previous window is contiguous with the current one.
        let (p_from, p_to) = HotWindow::ThreeDays.previous_range(now);
        assert_eq!(p_to, d3_from);
        assert_eq!((p_to - p_from).num_hours(), 72);
        let (pm_from, pm_to) = HotWindow::Month.previous_range(now);
        assert_eq!(pm_to, m_from);
        assert_eq!(pm_from.to_rfc3339(), "2026-10-31T16:00:00+00:00");

        // 近三月 = 含本月在内的三个自然月；上一窗口为再往前三个月。
        let (q_from, q_to) = HotWindow::ThreeMonths.range(now);
        assert_eq!(q_from.to_rfc3339(), "2026-09-30T16:00:00+00:00");
        assert_eq!(q_to.to_rfc3339(), "2026-12-31T16:00:00+00:00");
        let (pq_from, pq_to) = HotWindow::ThreeMonths.previous_range(now);
        assert_eq!(pq_to, q_from);
        assert_eq!(pq_from.to_rfc3339(), "2026-06-30T16:00:00+00:00");
    }

    #[test]
    fn trends_mark_new_up_and_hot() {
        let current = vec![
            ("新词".to_string(), 5),
            ("上升".to_string(), 8),
            ("老热词".to_string(), 4),
        ];
        let prev = vec![("上升".to_string(), 3), ("老热词".to_string(), 10)];
        let rows = compute_hot_trends(current, &prev);
        assert_eq!(rows[0].trend.as_deref(), Some("new"));
        assert_eq!(rows[1].trend.as_deref(), Some("up"));
        assert_eq!(rows[2].trend.as_deref(), Some("hot"));
    }
}
