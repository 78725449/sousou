//! 统一流量身份、令牌、事件与链接契约。
//!
//! 唯一实现目标：
//! - `ActorContext`：适配器边界构造一次，向下传；
//! - `TrafficToken`：`traffic_tokens` 唯一令牌表，`/start` 与 `/r/{token}` 共用；
//! - `TrafficEvent`：`traffic_events` 唯一可观测漏斗事件流；
//! - `TrafficLinkBuilder`：所有对外链接/深链的唯一签发出口。
//! 不按广告/互推/群验证/搜索结果各建一套 token 或事件表。

use crate::error::{Result, SousouError};
use crate::traits::StorageRepository;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// 统一入口类型。第三方搜索群监听不进入此枚举（它只属于采集域）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    #[default]
    BotPrivate,
    /// 自有搜索群：包含我们自己的 Bot，用户在群内搜索走同一搜索/渲染/事件链路。
    OwnSearchGroup,
    MiniApp,
    InlineQuery,
    DeepLink,
    Interpush,
    ContentEntry,
    GroupModule,
    Menu,
    AdminPreview,
    /// 仅用于历史迁移数据回填，不用于新签发。
    Legacy,
}

impl EntryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::BotPrivate => "bot_private",
            Self::OwnSearchGroup => "own_search_group",
            Self::MiniApp => "miniapp",
            Self::InlineQuery => "inline_query",
            Self::DeepLink => "deep_link",
            Self::Interpush => "interpush",
            Self::ContentEntry => "content_entry",
            Self::GroupModule => "group_module",
            Self::Menu => "menu",
            Self::AdminPreview => "admin_preview",
            Self::Legacy => "legacy",
        }
    }

    pub fn from_code(value: &str) -> Option<Self> {
        match value.trim() {
            "bot_private" | "bot_private_search" => Some(Self::BotPrivate),
            "own_search_group" | "bot_group" | "bot_group_search" | "search_group_bot_search" => {
                Some(Self::OwnSearchGroup)
            }
            "miniapp" | "miniapp_search" => Some(Self::MiniApp),
            "inline_query" => Some(Self::InlineQuery),
            "deep_link" => Some(Self::DeepLink),
            "interpush" | "interpromo_receive" => Some(Self::Interpush),
            "content_entry" => Some(Self::ContentEntry),
            "group_module" => Some(Self::GroupModule),
            "menu" => Some(Self::Menu),
            "admin_preview" => Some(Self::AdminPreview),
            "legacy" => Some(Self::Legacy),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ChatKind {
    Private,
    Group,
    Supergroup,
    Channel,
    #[default]
    Unknown,
}

impl ChatKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Group => "group",
            Self::Supergroup => "supergroup",
            Self::Channel => "channel",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum IdentitySource {
    TelegramMessage,
    TelegramCallback,
    TelegramInlineQuery,
    TelegramChosenInlineResult,
    TelegramInitData,
    ChatMemberUpdate,
    ChatJoinRequest,
    BotApi,
    SystemPreview,
    RedirectToken,
    #[default]
    Unknown,
}

impl IdentitySource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TelegramMessage => "telegram_message",
            Self::TelegramCallback => "telegram_callback",
            Self::TelegramInlineQuery => "telegram_inline_query",
            Self::TelegramChosenInlineResult => "telegram_chosen_inline_result",
            Self::TelegramInitData => "telegram_init_data",
            Self::ChatMemberUpdate => "chat_member_update",
            Self::ChatJoinRequest => "chat_join_request",
            Self::BotApi => "bot_api",
            Self::SystemPreview => "system_preview",
            Self::RedirectToken => "redirect_token",
            Self::Unknown => "unknown",
        }
    }
}

/// 令牌用途；所有功能共用 `traffic_tokens` 一张表。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrafficPurpose {
    SearchIntent,
    ResultOpen,
    AdClick,
    Interpush,
    GroupJoin,
    GroupVerify,
    Referral,
    CloneBot,
    MenuLink,
    ExternalLink,
    /// 每日日报内的推荐主体/内容入口（/start 记录日报点击并展示承接卡）。
    DailyDigest,
}

impl TrafficPurpose {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SearchIntent => "search_intent",
            Self::ResultOpen => "result_open",
            Self::AdClick => "ad_click",
            Self::Interpush => "interpush",
            Self::GroupJoin => "group_join",
            Self::GroupVerify => "group_verify",
            Self::Referral => "referral",
            Self::CloneBot => "clone_bot",
            Self::MenuLink => "menu_link",
            Self::ExternalLink => "external_link",
            Self::DailyDigest => "daily_digest",
        }
    }

    pub fn from_code(value: &str) -> Option<Self> {
        match value.trim() {
            "search_intent" => Some(Self::SearchIntent),
            "result_open" => Some(Self::ResultOpen),
            "ad_click" => Some(Self::AdClick),
            "interpush" => Some(Self::Interpush),
            "group_join" => Some(Self::GroupJoin),
            "group_verify" => Some(Self::GroupVerify),
            "referral" => Some(Self::Referral),
            "clone_bot" => Some(Self::CloneBot),
            "menu_link" => Some(Self::MenuLink),
            "external_link" => Some(Self::ExternalLink),
            "daily_digest" => Some(Self::DailyDigest),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AttributionLevel {
    /// 已验证 Telegram 更新 / initData / 专属挑战闭环。
    Exact,
    /// 本 Bot 直接操作且拿到真实 Telegram 用户。
    Direct,
    /// 令牌绑定，但 HTTP 跳转无法证明实际点击者（可能被转发）。
    TokenBound,
    /// 仅时间窗口关联，具有不确定性。
    Window,
    #[default]
    Unknown,
}

impl AttributionLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Direct => "direct",
            Self::TokenBound => "token_bound",
            Self::Window => "window",
            Self::Unknown => "unknown",
        }
    }
}

pub const TRAFFIC_EVENT_SERVED: &str = "served";
pub const TRAFFIC_EVENT_IMPRESSION: &str = "impression";
/// 泛化面内点击（搜索筛选回调、菜单/回调按钮等）；不同面的分母各自计算，不跨面汇总成 CTR。
pub const TRAFFIC_EVENT_CLICK: &str = "click";
/// Inline 结果被用户选中（`chosen_inline_result`）；不是普通搜索结果点击。
pub const TRAFFIC_EVENT_INLINE_CHOSEN: &str = "inline_chosen";
/// MiniApp 显式点赞；不是结果点击。
pub const TRAFFIC_EVENT_MINAPP_LIKE: &str = "miniapp_like";
/// MiniApp 普通结果在直开前主动上报的打开事件（客户端观测，不是 Telegram 到达证明，也不是中转点击）。
pub const TRAFFIC_EVENT_MINAPP_RESULT_OPEN: &str = "miniapp_result_open";
/// 广告点击（`TrafficPurpose::AdClick` 的 `/r` 或 MiniApp 外链打开）；与自然结果点击分开。
pub const TRAFFIC_EVENT_AD_CLICK: &str = "ad_click";
/// 深链到达/点击：Telegram 对 `t.me/<bot>?start=<token>` 只回传 `/start`，因此用
/// `bot_start` + `surface="deep_link"` 观测深链进入，不伪造独立的浏览器点击事件。
pub const TRAFFIC_EVENT_BOT_START: &str = "bot_start";
pub const TRAFFIC_EVENT_JOIN_REQUEST: &str = "join_request";
pub const TRAFFIC_EVENT_JOINED: &str = "joined";
pub const TRAFFIC_EVENT_VERIFIED: &str = "verified";
pub const TRAFFIC_EVENT_LEFT: &str = "left";
pub const TRAFFIC_EVENT_CONTENT_OPEN: &str = "content_open";

pub const TRAFFIC_EVENT_BOT_ADDED: &str = "bot_added";
/// 用户对推荐结果表达「不感兴趣」（发现页反馈闭环；不进入搜索排序的直接特征）。
pub const TRAFFIC_EVENT_NOT_INTERESTED: &str = "not_interested";

/// 适配器边界构造的用户上下文。Telegram 无关，供 Bot / MiniApp / 后台预览共用。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActorContext {
    /// 真实 Telegram 用户 ID；无法取得时为 None（并写 Unknown，不伪造）。
    pub tg_user_id: Option<i64>,
    pub identity_source: IdentitySource,
    pub bot_id: i64,
    pub bot_username: String,
    pub chat_id: Option<i64>,
    pub chat_type: ChatKind,
    pub entry_kind: EntryKind,
    /// 仅展示，不参与归因。
    pub display_name: String,
}

impl ActorContext {
    pub fn new(
        tg_user_id: Option<i64>,
        identity_source: IdentitySource,
        bot_id: i64,
        bot_username: impl Into<String>,
        chat_id: Option<i64>,
        chat_type: ChatKind,
        entry_kind: EntryKind,
        display_name: impl Into<String>,
    ) -> Self {
        Self {
            tg_user_id,
            identity_source,
            bot_id,
            bot_username: bot_username.into(),
            chat_id,
            chat_type,
            entry_kind,
            display_name: display_name.into(),
        }
    }

    pub fn preview() -> Self {
        Self {
            tg_user_id: Some(88_888_888),
            identity_source: IdentitySource::SystemPreview,
            bot_id: 0,
            bot_username: String::new(),
            chat_id: None,
            chat_type: ChatKind::Private,
            entry_kind: EntryKind::AdminPreview,
            display_name: "preview".to_string(),
        }
    }

    pub fn identity_known(&self) -> bool {
        self.tg_user_id.is_some_and(|uid| uid > 0)
    }

    pub fn with_entry(mut self, entry_kind: EntryKind) -> Self {
        self.entry_kind = entry_kind;
        self
    }
}

/// 每个事件携带的追踪引用；按契约至少一个 ID 非空（若都为空则归因为 unknown）。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrafficRef {
    pub traffic_token: Option<String>,
    pub search_task_id: Option<i64>,
    pub order_id: Option<i64>,
    pub campaign_id: Option<i64>,
}

impl TrafficRef {
    pub fn has_trace(&self) -> bool {
        self.traffic_token.as_deref().is_some_and(|v| !v.trim().is_empty())
            || self.search_task_id.is_some()
            || self.order_id.is_some()
            || self.campaign_id.is_some()
    }

    pub fn from_token(token: &TrafficToken) -> Self {
        Self {
            traffic_token: Some(token.token.clone()),
            search_task_id: token.search_task_id,
            order_id: token.order_id,
            campaign_id: token.campaign_id,
        }
    }
}

/// 随机 opaque token：`t` + 32 位十六进制（122 位熵），URL 与 Telegram payload 安全。
pub fn new_traffic_token() -> String {
    format!("t{}", uuid::Uuid::new_v4().simple())
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrafficToken {
    pub token: String,
    pub purpose: String,
    pub creator_tg_uid: i64,
    #[serde(default)]
    pub bot_id: i64,
    #[serde(default)]
    pub bot_username: String,
    #[serde(default)]
    pub entry_kind: String,
    #[serde(default)]
    pub search_task_id: Option<i64>,
    #[serde(default)]
    pub order_id: Option<i64>,
    #[serde(default)]
    pub campaign_id: Option<i64>,
    #[serde(default)]
    pub source_chat_id: Option<i64>,
    #[serde(default)]
    pub target_kind: String,
    #[serde(default)]
    pub target_ref: String,
    #[serde(default)]
    pub target_url: String,
    #[serde(default)]
    pub meta: Value,
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub single_use: bool,
    #[serde(default)]
    pub used_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub created_at: Option<DateTime<Utc>>,
}

impl TrafficToken {
    pub fn new(
        purpose: TrafficPurpose,
        creator_tg_uid: i64,
        bot_id: i64,
        bot_username: &str,
        entry_kind: EntryKind,
    ) -> Self {
        let now = Utc::now();
        let (expires_at, single_use) = match purpose {
            TrafficPurpose::GroupVerify => (Some(now + Duration::hours(24)), true),
            TrafficPurpose::Referral => (Some(now + Duration::days(180)), false),
            _ => (Some(now + Duration::days(30)), false),
        };
        Self {
            token: new_traffic_token(),
            purpose: purpose.as_str().to_string(),
            creator_tg_uid,
            bot_id,
            bot_username: bot_username.trim().to_string(),
            entry_kind: entry_kind.as_str().to_string(),
            search_task_id: None,
            order_id: None,
            campaign_id: None,
            source_chat_id: None,
            target_kind: String::new(),
            target_ref: String::new(),
            target_url: String::new(),
            meta: json!({}),
            expires_at,
            single_use,
            used_at: None,
            created_at: Some(now),
        }
    }

    pub fn purpose_enum(&self) -> Option<TrafficPurpose> {
        TrafficPurpose::from_code(&self.purpose)
    }

    pub fn entry_kind_enum(&self) -> EntryKind {
        EntryKind::from_code(&self.entry_kind).unwrap_or(EntryKind::Legacy)
    }

    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        self.expires_at.is_some_and(|exp| exp <= now)
    }

    pub fn is_usable(&self, now: DateTime<Utc>) -> bool {
        !self.is_expired(now) && !(self.single_use && self.used_at.is_some())
    }
}

/// 统一漏斗事件（`traffic_events` 的唯一结构）。广告曝光/点击也用此结构。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TrafficEvent {
    #[serde(default)]
    pub id: i64,
    pub event_type: String,
    #[serde(default)]
    pub occurred_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub received_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub tg_user_id: Option<i64>,
    #[serde(default)]
    pub identity_source: String,
    #[serde(default)]
    pub traffic_token: Option<String>,
    #[serde(default)]
    pub search_task_id: Option<i64>,
    #[serde(default)]
    pub order_id: Option<i64>,
    #[serde(default)]
    pub campaign_id: Option<i64>,
    #[serde(default)]
    pub entry_kind: String,
    #[serde(default)]
    pub surface: String,
    #[serde(default)]
    pub bot_username: String,
    #[serde(default)]
    pub source_chat_id: Option<i64>,
    #[serde(default)]
    pub source_group_id: Option<i64>,
    #[serde(default)]
    pub target_kind: String,
    #[serde(default)]
    pub target_ref: String,
    #[serde(default)]
    pub target_url: String,
    #[serde(default)]
    pub placement: String,
    #[serde(default)]
    pub rank_position: Option<i32>,
    #[serde(default)]
    pub query_norm: String,
    #[serde(default)]
    pub matched_keyword_norm: String,
    #[serde(default)]
    pub attribution_level: String,
    #[serde(default)]
    pub meta: Value,
    #[serde(default)]
    pub dedupe_key: Option<String>,
}

impl Default for TrafficEvent {
    fn default() -> Self {
        Self {
            id: 0,
            event_type: String::new(),
            occurred_at: None,
            received_at: None,
            tg_user_id: None,
            identity_source: IdentitySource::Unknown.as_str().to_string(),
            traffic_token: None,
            search_task_id: None,
            order_id: None,
            campaign_id: None,
            entry_kind: EntryKind::Legacy.as_str().to_string(),
            surface: String::new(),
            bot_username: String::new(),
            source_chat_id: None,
            source_group_id: None,
            target_kind: String::new(),
            target_ref: String::new(),
            target_url: String::new(),
            placement: String::new(),
            rank_position: None,
            query_norm: String::new(),
            matched_keyword_norm: String::new(),
            attribution_level: AttributionLevel::Unknown.as_str().to_string(),
            meta: json!({}),
            dedupe_key: None,
        }
    }
}

impl TrafficEvent {
    pub fn new(event_type: &str, actor: &ActorContext, trace: &TrafficRef) -> Self {
        let attribution = if actor.identity_known() && trace.has_trace() {
            AttributionLevel::Direct
        } else {
            AttributionLevel::Unknown
        };
        Self {
            event_type: event_type.to_string(),
            tg_user_id: actor.tg_user_id.filter(|uid| *uid > 0),
            identity_source: actor.identity_source.as_str().to_string(),
            traffic_token: trace.traffic_token.clone(),
            search_task_id: trace.search_task_id,
            order_id: trace.order_id,
            campaign_id: trace.campaign_id,
            entry_kind: actor.entry_kind.as_str().to_string(),
            bot_username: actor.bot_username.clone(),
            source_chat_id: actor.chat_id,
            attribution_level: attribution.as_str().to_string(),
            occurred_at: Some(Utc::now()),
            received_at: Some(Utc::now()),
            ..Self::default()
        }
    }

    pub fn with_attribution(mut self, level: AttributionLevel) -> Self {
        self.attribution_level = level.as_str().to_string();
        self
    }

    pub fn with_surface(mut self, surface: &str) -> Self {
        self.surface = surface.to_string();
        self
    }

    pub fn with_entry_kind(mut self, kind: EntryKind) -> Self {
        self.entry_kind = kind.as_str().to_string();
        self
    }

    pub fn with_target(
        mut self,
        kind: &str,
        reference: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        self.target_kind = kind.to_string();
        self.target_ref = reference.into();
        self.target_url = url.into();
        self
    }

    pub fn with_source_group(mut self, group_id: Option<i64>) -> Self {
        self.source_group_id = group_id;
        self
    }

    pub fn with_placed(mut self, placement: &str, rank: Option<i32>) -> Self {
        self.placement = placement.to_string();
        self.rank_position = rank;
        self
    }

    pub fn with_dedupe(mut self, key: impl Into<String>) -> Self {
        let key = key.into();
        self.dedupe_key = if key.trim().is_empty() { None } else { Some(key) };
        self
    }

    pub fn with_meta(mut self, meta: Value) -> Self {
        self.meta = meta;
        self
    }
}

/// 单个 `surface` 的原始计数。比率只在相同语义口径内计算，不把不同 surface 混在一起。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrafficSurfaceMetrics {
    pub surface: String,
    pub served: u64,
    pub impressions: u64,
    pub clicks: u64,
    pub inline_chosen: u64,
    pub miniapp_like: u64,
    #[serde(default)]
    pub miniapp_result_opens: u64,
    pub ad_clicks: u64,
    pub bot_starts: u64,
    pub content_opens: u64,
    pub not_interested: u64,
    pub other_events: u64,
}

impl TrafficSurfaceMetrics {
    pub fn impression_rate(&self) -> Option<f64> {
        (self.served > 0).then(|| self.impressions as f64 / self.served as f64)
    }

    pub fn click_rate(&self) -> Option<f64> {
        (self.impressions > 0).then(|| self.clicks as f64 / self.impressions as f64)
    }
}

/// 广告口径：曝光取带 `order_id/campaign_id` 的 impression，点击只取 `ad_click`。
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrafficAdMetrics {
    pub impressions: u64,
    pub clicks: u64,
}

impl TrafficAdMetrics {
    pub fn click_rate(&self) -> Option<f64> {
        (self.impressions > 0).then(|| self.clicks as f64 / self.impressions as f64)
    }
}

/// 统一口径汇总：`traffic_events` 仍是唯一事实流，本结构只按 surface / 事件语义做可审计聚合。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrafficFunnelSummary {
    /// 自然搜索结果面（`surface=search_results`）：直链原帖不写点击，因此 `clicks` 仅供未来显式点击语义使用。
    pub natural_results: TrafficSurfaceMetrics,
    /// 广告面：广告曝光与广告点击单独成对，不混入自然结果漏斗。
    pub ads: TrafficAdMetrics,
    /// 每个 surface 的原始计数（含 search_results / search / inline_query / miniapp_like / redirect / deep_link 等）。
    pub surfaces: Vec<TrafficSurfaceMetrics>,
}

impl TrafficFunnelSummary {
    pub fn total_inline_chosen(&self) -> u64 {
        self.surfaces.iter().map(|s| s.inline_chosen).sum()
    }

    pub fn total_miniapp_like(&self) -> u64 {
        self.surfaces.iter().map(|s| s.miniapp_like).sum()
    }

    /// MiniApp 客户端结果打开上报总数（独立语义；不并入自然结果 click_rate）。
    pub fn total_miniapp_result_opens(&self) -> u64 {
        self.surfaces.iter().map(|s| s.miniapp_result_opens).sum()
    }

    /// 深链点击/到达：`surface=deep_link` 的 `bot_start`（Telegram `/start` 唯一可观测证据）。
    pub fn deep_link_clicks(&self) -> u64 {
        self.surfaces
            .iter()
            .filter(|s| s.surface == "deep_link")
            .map(|s| s.bot_starts)
            .sum()
    }
}

/// 按语义聚合流量事件；不计算跨 surface / 跨事件类型的混合 CTR。
pub fn summarize_traffic_funnel(events: &[TrafficEvent]) -> TrafficFunnelSummary {
    use std::collections::BTreeMap;
    let mut by_surface: BTreeMap<String, TrafficSurfaceMetrics> = BTreeMap::new();
    let mut ads = TrafficAdMetrics::default();
    for event in events {
        let surface = if event.surface.trim().is_empty() {
            "unknown"
        } else {
            event.surface.trim()
        };
        let row = by_surface
            .entry(surface.to_string())
            .or_insert_with(|| TrafficSurfaceMetrics {
                surface: surface.to_string(),
                ..Default::default()
            });
        let is_ad_target = event.order_id.is_some() || event.campaign_id.is_some();
        match event.event_type.as_str() {
            TRAFFIC_EVENT_SERVED => row.served += 1,
            TRAFFIC_EVENT_IMPRESSION => {
                row.impressions += 1;
                if is_ad_target {
                    ads.impressions += 1;
                }
            }
            TRAFFIC_EVENT_CLICK => row.clicks += 1,
            TRAFFIC_EVENT_AD_CLICK => {
                row.ad_clicks += 1;
                ads.clicks += 1;
            }
            TRAFFIC_EVENT_INLINE_CHOSEN => row.inline_chosen += 1,
            TRAFFIC_EVENT_MINAPP_LIKE => row.miniapp_like += 1,
            TRAFFIC_EVENT_MINAPP_RESULT_OPEN => row.miniapp_result_opens += 1,
            TRAFFIC_EVENT_BOT_START => row.bot_starts += 1,
            TRAFFIC_EVENT_CONTENT_OPEN => row.content_opens += 1,
            TRAFFIC_EVENT_NOT_INTERESTED => row.not_interested += 1,
            _ => row.other_events += 1,
        }
    }
    let surfaces: Vec<TrafficSurfaceMetrics> = by_surface.into_values().collect();
    let natural_results = surfaces
        .iter()
        .find(|s| s.surface == "search_results")
        .cloned()
        .unwrap_or_else(|| TrafficSurfaceMetrics {
            surface: "search_results".to_string(),
            ..Default::default()
        });
    TrafficFunnelSummary {
        natural_results,
        ads,
        surfaces,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RenderMode {
    /// 真实用户请求：允许签发 token、写事件。
    #[default]
    Live,
    /// 后台编排/测试预览：不写 token、不写事件，链接保持原样。
    Preview,
}

/// `mint_token` / `tracked_redirect` 的一次调用参数（§5.3 T4：8 参收成 1 个 request）。
pub struct MintRequest<'a> {
    pub actor: &'a ActorContext,
    pub trace: &'a TrafficRef,
    pub purpose: TrafficPurpose,
    pub target_kind: &'a str,
    pub target_ref: &'a str,
    pub target_url: &'a str,
    pub entry_kind: EntryKind,
    pub meta: Value,
}

/// 唯一链接构建器：Bot / MiniApp / 后续互推均经此签发 token。
/// 网页端负责把 `PageView` 的原始 URL 交给 `wrap_url`，不各自拼 token。
pub struct TrafficLinkBuilder<'a> {
    pub storage: &'a dyn StorageRepository,
    pub bot_id: i64,
    pub bot_username: String,
    pub public_base_url: Option<String>,
    pub mode: RenderMode,
}

impl<'a> TrafficLinkBuilder<'a> {
    pub fn new(
        storage: &'a dyn StorageRepository,
        bot_id: i64,
        bot_username: impl Into<String>,
        public_base_url: Option<&str>,
        mode: RenderMode,
    ) -> Self {
        Self {
            storage,
            bot_id,
            bot_username: bot_username.into().trim().to_string(),
            public_base_url: public_base_url.map(|s| s.trim().trim_end_matches('/').to_string()),
            mode,
        }
    }

    pub fn live(
        storage: &'a dyn StorageRepository,
        bot_id: i64,
        bot_username: impl Into<String>,
        public_base_url: Option<&str>,
    ) -> Self {
        Self::new(storage, bot_id, bot_username, public_base_url, RenderMode::Live)
    }

    pub fn preview(
        storage: &'a dyn StorageRepository,
        bot_id: i64,
        bot_username: impl Into<String>,
        public_base_url: Option<&str>,
    ) -> Self {
        Self::new(storage, bot_id, bot_username, public_base_url, RenderMode::Preview)
    }

    pub fn is_live(&self) -> bool {
        self.mode == RenderMode::Live
    }

    pub fn public_origin(&self) -> Option<String> {
        let base = self.public_base_url.as_deref()?.trim();
        if base.starts_with("https://") || base.starts_with("http://") {
            Some(base.trim_end_matches('/').to_string())
        } else {
            None
        }
    }

    pub fn telegram_start_link(&self, token: &str) -> Option<String> {
        let bot = self.bot_username.trim();
        if bot.is_empty() {
            None
        } else {
            Some(format!("https://t.me/{bot}?start={token}"))
        }
    }

    pub fn is_own_redirect(&self, url: &url::Url) -> bool {
        let Some(origin) = self.public_origin() else { return false };
        let Ok(base) = url::Url::parse(&origin) else { return false };
        url.host_str() == base.host_str()
            && url.port_or_known_default() == base.port_or_known_default()
            && url.path().starts_with("/r/")
    }

    pub async fn mint_token(&self, req: &MintRequest<'_>) -> Result<TrafficToken> {
        let MintRequest {
            actor,
            trace,
            purpose,
            target_kind,
            target_ref,
            target_url,
            entry_kind,
            meta,
        } = req;
        let mut meta = if meta.is_null() { json!({}) } else { meta.clone() };
        if self.mode == RenderMode::Preview {
            return Err(SousouError::Storage(
                "traffic token minting is disabled in preview mode".into(),
            ));
        }
        let mut token = TrafficToken::new(
            *purpose,
            actor.tg_user_id.unwrap_or(0),
            self.bot_id,
            &self.bot_username,
            *entry_kind,
        );
        token.search_task_id = trace.search_task_id;
        token.order_id = trace.order_id;
        token.campaign_id = trace.campaign_id;
        token.source_chat_id = actor.chat_id;
        token.target_kind = target_kind.to_string();
        token.target_ref = target_ref.to_string();
        token.target_url = target_url.to_string();
        // 保留上游令牌引用，形成可回溯的链路（同一 search_task_id/order_id 之外的第二层血缘）。
        if let (Some(parent), Some(obj)) = (
            trace
                .traffic_token
                .as_deref()
                .map(str::trim)
                .filter(|v| !v.is_empty() && *v != token.token.as_str()),
            meta.as_object_mut(),
        ) {
            obj.entry("parent_token".to_string())
                .or_insert_with(|| json!(parent));
        }
        token.meta = meta;
        self.storage
            .create_traffic_tokens(std::slice::from_ref(&token))
            .await?;
        Ok(token)
    }

    pub async fn tracked_redirect(&self, req: &MintRequest<'_>) -> Result<Option<String>> {
        if !self.is_live() {
            return Ok(None);
        }
        let Some(origin) = self.public_origin() else {
            return Ok(None);
        };
        let token = self.mint_token(req).await?;
        Ok(Some(format!("{origin}/r/{}", token.token)))
    }

    pub async fn search_deep_link(
        &self,
        actor: &ActorContext,
        trace: &TrafficRef,
        keyword: &str,
        entry_kind: EntryKind,
        placement: &str,
    ) -> Result<Option<String>> {
        if !self.is_live() || self.bot_username.trim().is_empty() {
            return Ok(None);
        }
        let keyword = keyword.trim();
        if keyword.is_empty() {
            return Ok(None);
        }
        let token = self
            .mint_token(&MintRequest {
                actor,
                trace,
                purpose: TrafficPurpose::SearchIntent,
                target_kind: "search_keyword",
                target_ref: keyword,
                target_url: keyword,
                entry_kind,
                meta: json!({ "keyword": keyword, "placement": placement }),
            })
            .await?;
        Ok(self.telegram_start_link(&token.token))
    }

    pub async fn referral_deep_link(
        &self,
        inviter_uid: i64,
        entry_kind: EntryKind,
    ) -> Result<Option<String>> {
        if !self.is_live() || self.bot_username.trim().is_empty() || inviter_uid <= 0 {
            return Ok(None);
        }
        let actor = ActorContext::new(
            Some(inviter_uid),
            IdentitySource::BotApi,
            self.bot_id,
            &self.bot_username,
            None,
            ChatKind::Private,
            entry_kind,
            String::new(),
        );
        let token = self
            .mint_token(&MintRequest {
                actor: &actor,
                trace: &TrafficRef::default(),
                purpose: TrafficPurpose::Referral,
                target_kind: "referral_uid",
                target_ref: &inviter_uid.to_string(),
                target_url: &inviter_uid.to_string(),
                entry_kind,
                meta: json!({ "inviter_uid": inviter_uid }),
            })
            .await?;
        Ok(self.telegram_start_link(&token.token))
    }

    /// 用户克隆 BOT 的「克隆机器人」入口 → 主 BOT `/start <token>` 直达克隆页。
    pub async fn clone_bot_deep_link(
        &self,
        actor: &ActorContext,
        trace: &TrafficRef,
        target_bot_username: &str,
        page_key: &str,
        entry_kind: EntryKind,
    ) -> Result<Option<String>> {
        if !self.is_live() {
            return Ok(None);
        }
        let target = target_bot_username.trim().trim_start_matches('@');
        if target.is_empty() {
            return Ok(None);
        }
        let token = self
            .mint_token(&MintRequest {
                actor,
                trace,
                purpose: TrafficPurpose::CloneBot,
                target_kind: "bot_clone",
                target_ref: target,
                target_url: &format!("https://t.me/{target}"),
                entry_kind,
                meta: json!({ "target_bot": target, "page": page_key }),
            })
            .await?;
        Ok(Some(format!("https://t.me/{target}?start={}", token.token)))
    }

    /// 将一个原始外链/深链转换为唯一可追踪形式：
    /// - 自己的 `/r/{token}` 与 `t.me/<bot>?start=<token>` 原样保留；
    /// - `start=q_*` / `start=a_*`（旧渲染意图）在发送前换成 `traffic_tokens`；
    /// - 其他外链统一走 `/r/{token}`；`startgroup`/`startchannel` 保留原样（由 my_chat_member 补记）。
    pub async fn wrap_url(
        &self,
        actor: &ActorContext,
        trace: &TrafficRef,
        raw_url: &str,
        entry_kind: EntryKind,
    ) -> Result<String> {
        let raw = raw_url.trim();
        if raw.is_empty() || !self.is_live() {
            return Ok(raw_url.to_string());
        }
        let Ok(url) = url::Url::parse(raw) else {
            return Ok(raw_url.to_string());
        };
        if !matches!(url.scheme(), "http" | "https") {
            return Ok(raw_url.to_string());
        }
        if self.is_own_redirect(&url) {
            return Ok(raw_url.to_string());
        }
        let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        let is_telegram = host == "t.me" || host == "telegram.me" || host == "www.t.me";
        if is_telegram {
            let first = url
                .path()
                .trim_start_matches('/')
                .split('/')
                .next()
                .unwrap_or_default();
            // Telegram 原生 BotFather / Managed Bots 流程链接必须原样直达：
            // - t.me/BotFather[?start=...]：打开 BotFather 并携带命令载荷
            // - t.me/newbot/<manager>/<suggested>：Telegram 原生快捷创建机器人对话框
            if first.eq_ignore_ascii_case("botfather") || first.eq_ignore_ascii_case("newbot") {
                return Ok(raw_url.to_string());
            }
            if first.eq_ignore_ascii_case(self.bot_username.trim()) {
                if let Some(payload) = url
                    .query_pairs()
                    .find(|(k, _)| k == "start")
                    .map(|(_, v)| v.into_owned())
                {
                    if let Some(qid) = payload.strip_prefix("q_") {
                        if let Ok(Some(keyword)) = self.storage.get_query_token(qid).await {
                            if let Some(link) = self
                                .search_deep_link(actor, trace, &keyword, entry_kind, "")
                                .await?
                            {
                                return Ok(link);
                            }
                        }
                    }
                    if let Some(rest) = payload.strip_prefix("a_") {
                        if let Ok(inviter_uid) = rest.parse::<i64>() {
                            if let Some(link) = self
                                .referral_deep_link(inviter_uid, entry_kind)
                                .await?
                            {
                                return Ok(link);
                            }
                        }
                    }
                }
                // 已是我们签发的 token，或自定义 start 参数：原样保留。
                return Ok(raw_url.to_string());
            }
            // 跨 BOT 深链（如克隆入口跳主 BOT `/start <clone_token>`）：源头已签发 token，
            // 原样保留直达 Telegram，不再包成 HTTP `/r/{token}`。
            if let Some(payload) = url
                .query_pairs()
                .find(|(k, _)| k == "start")
                .map(|(_, v)| v.into_owned())
            {
                if let Ok(Some(existing)) = self.storage.get_traffic_token(&payload).await {
                    if existing.purpose_enum() == Some(TrafficPurpose::CloneBot)
                        && existing
                            .target_ref
                            .trim()
                            .trim_start_matches('@')
                            .eq_ignore_ascii_case(first)
                    {
                        return Ok(raw_url.to_string());
                    }
                }
            }
            // 其他 t.me 目标（频道/群组/帖子/分享等）：统一 HTTP 跳转（若配置了 public base）。
            if let Some(redirect) = self
                .tracked_redirect(&MintRequest {
                    actor,
                    trace,
                    purpose: TrafficPurpose::MenuLink,
                    target_kind: "telegram_url",
                    target_ref: raw,
                    target_url: raw,
                    entry_kind,
                    meta: json!({ "origin_surface": "page_link" }),
                })
                .await?
            {
                return Ok(redirect);
            }
            return Ok(raw_url.to_string());
        }
        if let Some(redirect) = self
            .tracked_redirect(&MintRequest {
                actor,
                trace,
                purpose: TrafficPurpose::MenuLink,
                target_kind: "external_url",
                target_ref: raw,
                target_url: raw,
                entry_kind,
                meta: json!({ "origin_surface": "page_link" }),
            })
            .await?
        {
            return Ok(redirect);
        }
        Ok(raw_url.to_string())
    }
}

#[cfg(test)]
mod funnel_tests {
    use super::*;

    fn event(event_type: &str, surface: &str) -> TrafficEvent {
        TrafficEvent {
            event_type: event_type.to_string(),
            surface: surface.to_string(),
            occurred_at: Some(Utc::now()),
            received_at: Some(Utc::now()),
            ..TrafficEvent::default()
        }
    }

    #[test]
    fn funnel_separates_natural_results_ads_inline_likes_and_deep_links() {
        let mut ad_impression = event(TRAFFIC_EVENT_IMPRESSION, "search");
        ad_impression.order_id = Some(9);
        let mut ad_click = event(TRAFFIC_EVENT_AD_CLICK, "redirect");
        ad_click.order_id = Some(9);

        let events = vec![
            event(TRAFFIC_EVENT_SERVED, "search_results"),
            event(TRAFFIC_EVENT_IMPRESSION, "search_results"),
            event(TRAFFIC_EVENT_SERVED, "search_results"),
            ad_impression,
            event(TRAFFIC_EVENT_CLICK, "search_callback"),
            event(TRAFFIC_EVENT_INLINE_CHOSEN, "inline_query"),
            event(TRAFFIC_EVENT_MINAPP_LIKE, "miniapp_like"),
            event(TRAFFIC_EVENT_MINAPP_RESULT_OPEN, "miniapp_result"),
            ad_click,
            event(TRAFFIC_EVENT_BOT_START, "deep_link"),
        ];
        let summary = summarize_traffic_funnel(&events);
        assert_eq!(summary.natural_results.served, 2);
        assert_eq!(summary.natural_results.impressions, 1);
        assert_eq!(summary.natural_results.clicks, 0, "search_callback is not a result click");
        assert_eq!(summary.ads.impressions, 1);
        assert_eq!(summary.ads.clicks, 1);
        assert_eq!(summary.ads.click_rate(), Some(1.0));
        assert_eq!(summary.total_inline_chosen(), 1);
        assert_eq!(summary.total_miniapp_like(), 1);
        assert_eq!(summary.total_miniapp_result_opens(), 1);
        assert_eq!(summary.natural_results.clicks, 0);
        assert_eq!(summary.deep_link_clicks(), 1);
        let miniapp_result = summary
            .surfaces
            .iter()
            .find(|s| s.surface == "miniapp_result")
            .unwrap();
        assert_eq!(miniapp_result.miniapp_result_opens, 1);
        assert_eq!(miniapp_result.clicks, 0);

        let redirect = summary.surfaces.iter().find(|s| s.surface == "redirect").unwrap();
        assert_eq!(redirect.clicks, 0);
        assert_eq!(redirect.ad_clicks, 1);
    }
}