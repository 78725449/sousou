//! 统一广告模块：SOSO 6 类广告位目录 + itboy 风格订单生命周期。
//!
//! 架构：
//! - `AdSlot`：广告产品目录（价格、时长、容量、目标群/频道、分成比例）。
//! - `AdOrder`：唯一购买与生命周期快照（幂等 request_key、审核、投放、到期、退款）。
//! - 搜索类订单审核通过后由存储层生成 `ad_campaigns` 投放影子（prepaid=true，不再按千次扣钱包）；
//! - 频道/群组订单激活后由统一收益引擎按 `revenue_share_bps` 以 `channel_revenue` 分账。

use crate::earning::{
    EarningCreditOutcome, EarningCreditRequest, TX_KIND_CHANNEL_REVENUE, beijing_day,
};
use crate::error::{Result, SousouError};
use crate::traits::StorageRepository;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const AD_KIND_KEYWORD_RANK: &str = "keyword_rank";
pub const AD_KIND_BRAND_CERT: &str = "brand_cert";
pub const AD_KIND_SEARCH_TOP_CAROUSEL: &str = "search_top_carousel";
pub const AD_KIND_SEARCH_BOTTOM_BUTTON: &str = "search_bottom_button";
pub const AD_KIND_GROUP_PINNED_CAROUSEL: &str = "group_pinned_carousel";
pub const AD_KIND_CHANNEL_AD: &str = "channel_ad";

pub const AD_KEYWORD_RANK_COUNT: i32 = 10;
pub const AD_KEYWORD_QUOTE_TTL_HOURS: i64 = 24;

pub const AD_KIND_OPTIONS: &[(&str, &str)] = &[
    (AD_KIND_KEYWORD_RANK, "关键词排名广告"),
    (AD_KIND_BRAND_CERT, "品牌认证广告"),
    (AD_KIND_SEARCH_TOP_CAROUSEL, "搜索结果顶部轮播广告"),
    (AD_KIND_SEARCH_BOTTOM_BUTTON, "搜索结果底部按钮广告"),
    (AD_KIND_GROUP_PINNED_CAROUSEL, "群组置顶轮播广告"),
    (AD_KIND_CHANNEL_AD, "频道广告"),
];

pub fn ad_kind_valid(kind: &str) -> bool {
    AD_KIND_OPTIONS.iter().any(|(k, _)| *k == kind)
}

pub fn ad_kind_label(kind: &str) -> &'static str {
    AD_KIND_OPTIONS
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, label)| *label)
        .unwrap_or("广告位")
}

/// 是否需要投放进目标群/频道（由运营/投放流程确认）。
pub fn ad_kind_is_external(kind: &str) -> bool {
    matches!(kind, AD_KIND_GROUP_PINNED_CAROUSEL | AD_KIND_CHANNEL_AD)
}

/// 是否需要关键词/品牌词。
pub fn ad_kind_requires_keyword(kind: &str) -> bool {
    matches!(kind, AD_KIND_KEYWORD_RANK | AD_KIND_BRAND_CERT)
}

/// 是否可使用关键词定向（必填或可选）。
pub fn ad_kind_uses_keyword(kind: &str) -> bool {
    ad_kind_requires_keyword(kind)
        || matches!(
            kind,
            AD_KIND_SEARCH_TOP_CAROUSEL | AD_KIND_SEARCH_BOTTOM_BUTTON
        )
}

/// 搜索类订单 → `ad_campaigns.placement` 映射；外部投放和固定名次库存返回 None。
/// 关键词排名由 `ad_orders.rank_position` 直接投放，不进入通用竞价影子。
pub fn ad_placement_for_kind(kind: &str) -> Option<&'static str> {
    match kind {
        AD_KIND_BRAND_CERT => Some("brand"),
        AD_KIND_SEARCH_TOP_CAROUSEL => Some("search_top"),
        AD_KIND_SEARCH_BOTTOM_BUTTON => Some("button_sponsor"),
        _ => None,
    }
}

/// 搜索类广告带关键词时，名额按同一广告位的同一关键词隔离；全局投放按广告位整体计数。
pub fn ad_capacity_scoped_by_keyword(kind: &str, keyword: &str) -> bool {
    ad_placement_for_kind(kind).is_some() && !keyword.trim().is_empty()
}

/// 外部广告目标地址：Telegram 数字 chat_id 或 @username。
pub fn ad_target_chat_valid(target: &str) -> bool {
    let t = target.trim();
    t.parse::<i64>().is_ok()
        || (t.starts_with('@')
            && t.len() > 1
            && t.chars().count() <= 64
            && !t.contains(char::is_whitespace))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AdSlot {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub slot_key: String,
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub description: String,
    pub price_cents: i64,
    pub duration_days: i32,
    pub capacity: i32,
    #[serde(default)]
    pub target_chat: String,
    #[serde(default)]
    pub revenue_share_bps: i32,
    /// 仅 keyword_rank：第 1–10 名的月价（分）；空数组表示全部回退 price_cents。
    #[serde(default)]
    pub rank_prices_cents: Vec<i64>,
    #[serde(default)]
    pub enabled: bool,
}

/// 关键词排名第 `rank` 名（1–10）的报价快照；定价公式未验证时由后台配置台架给出。
pub fn keyword_rank_price_cents(slot: &AdSlot, rank: i32) -> Option<i64> {
    if slot.kind != AD_KIND_KEYWORD_RANK || !(1..=AD_KEYWORD_RANK_COUNT).contains(&rank) {
        return None;
    }
    if slot.rank_prices_cents.is_empty() {
        Some(slot.price_cents)
    } else {
        slot.rank_prices_cents.get((rank - 1) as usize).copied()
    }
}

/// 通用广告库存提醒键：关键词排名使用 `keyword_rank:<keyword_norm>:<rank>`。
pub fn keyword_rank_inventory_key(keyword: &str, rank: i32) -> String {
    format!("keyword_rank:{}:{rank}", crate::keyword::normalize_keyword(keyword))
}

/// 关键词流量与库存的统一特征快照。所有关键词页面、报价与后续模型都读这一种结构。
/// 未验证的 SOSO 指标（如“关联展现”的最终定义）不在快照中臆造字段。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct KeywordTrafficSnapshot {
    pub keyword_norm: String,
    pub computed_at: DateTime<Utc>,
    pub yesterday_searches: i64,
    pub day_before_searches: i64,
    pub seven_day_searches: i64,
    pub seven_day_unique_searchers: i64,
    /// 当日报价使用的“当日之前完整 7 日”窗口与聚合值（每日报价只读此窗口，不含当天未完成数据）。
    pub pricing_week_start: DateTime<Utc>,
    pub pricing_week_end: DateTime<Utc>,
    pub pricing_week_searches: i64,
    pub pricing_week_unique_searchers: i64,
    /// 关联展现：组合词补位产生的曝光（精确词已有广告时不触发，优先级由投放合成器保证）。
    pub related_impressions_yesterday: i64,
    pub related_impressions_day_before: i64,
    pub occupied_ranks: usize,
    pub open_ranks: usize,
    pub reminder_count: i64,
    /// 已支付订单（待审核/生效/完成）近 30 天数量与最近成交价，作为成交支撑候选事实。
    pub paid_orders_30d: i64,
    pub last_paid_price_cents: Option<i64>,
    pub ad_impressions_yesterday: i64,
    pub ad_clicks_yesterday: i64,
}

impl KeywordTrafficSnapshot {
    pub fn empty(keyword_norm: impl Into<String>, capacity: i32, now: DateTime<Utc>) -> Self {
        let open = capacity.max(0) as usize;
        let (pricing_week_start, pricing_week_end) = crate::keyword::pricing_week_window(now);
        Self {
            keyword_norm: keyword_norm.into(),
            computed_at: now,
            yesterday_searches: 0,
            day_before_searches: 0,
            seven_day_searches: 0,
            seven_day_unique_searchers: 0,
            pricing_week_start,
            pricing_week_end,
            pricing_week_searches: 0,
            pricing_week_unique_searchers: 0,
            related_impressions_yesterday: 0,
            related_impressions_day_before: 0,
            occupied_ranks: 0,
            open_ranks: open,
            reminder_count: 0,
            paid_orders_30d: 0,
            last_paid_price_cents: None,
            ad_impressions_yesterday: 0,
            ad_clicks_yesterday: 0,
        }
    }
}

pub fn validate_ad_slot(slot: &AdSlot) -> Result<()> {
    let bad = |msg: &str| Err(SousouError::Config(format!("ad_slot: {msg}")));
    if slot.name.trim().is_empty() || slot.name.chars().count() > 80 {
        return bad("名称必填且不超过 80 字");
    }
    if !ad_kind_valid(slot.kind.trim()) {
        return bad("未知广告类型");
    }
    if slot.description.chars().count() > 500 {
        return bad("说明不超过 500 字");
    }
    if slot.price_cents < 0 {
        return bad("价格不能为负");
    }
    if !(1..=365).contains(&slot.duration_days) {
        return bad("投放天数须为 1–365");
    }
    if !(1..=50).contains(&slot.capacity) {
        return bad("容量须为 1–50");
    }
    if !(0..=10_000).contains(&slot.revenue_share_bps) {
        return bad("分成比例须为 0–10000 bps");
    }
    if slot.target_chat.chars().count() > 64 {
        return bad("目标群/频道地址过长");
    }
    if slot.enabled && ad_kind_is_external(slot.kind.trim()) && slot.target_chat.trim().is_empty() {
        return bad("群组/频道广告位启用前必须填写目标群 ID 或 @频道名");
    }
    if slot.kind == AD_KIND_KEYWORD_RANK {
        if !slot.rank_prices_cents.is_empty() {
            if slot.rank_prices_cents.len() != AD_KEYWORD_RANK_COUNT as usize {
                return bad("关键词排名价格必须恰好配置 10 个名次");
            }
            if slot.rank_prices_cents.iter().any(|p| *p < 0) {
                return bad("关键词排名价格不能为负");
            }
        }
    } else if !slot.rank_prices_cents.is_empty() {
        return bad("只有关键词排名广告位可以配置名次价格");
    }
    Ok(())
}

/// 订单创建输入。普通广告价格/时长/名额/目标/分成从 `ad_slots` 快照；
/// `quoted_price_cents` 与 `quote_snapshot` 只允许关键词排名的统一报价路径写入。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AdOrderDraft {
    pub slot_id: i64,
    #[serde(default)]
    pub request_key: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub target_url: String,
    #[serde(default)]
    pub keyword: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub match_mode: String,
    #[serde(default)]
    pub is_nsfw: bool,
    /// 仅外部广告：覆盖广告位默认目标；留空使用 slot.target_chat。
    #[serde(default)]
    pub target_chat: String,
    /// 仅 keyword_rank：购买名次（1–10）；从 ad_slots.rank_prices_cents 快照价格。
    #[serde(default)]
    pub rank_position: Option<i32>,
    /// 仅 keyword_rank：由统一报价函数计算后传入；存储层不信任外部输入直接覆盖其它类型价格。
    #[serde(default)]
    pub quoted_price_cents: Option<i64>,
    /// 仅 keyword_rank：报价时的特征快照与计算依据（JSONB）。
    #[serde(default)]
    pub quote_snapshot: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AdOrder {
    pub id: i64,
    pub owner_tg_uid: i64,
    pub slot_id: i64,
    pub request_key: String,
    pub slot_name: String,
    pub kind: String,
    pub price_cents: i64,
    pub duration_days: i32,
    pub target_chat: String,
    #[serde(default)]
    pub rank_position: Option<i32>,
    #[serde(default)]
    pub quote_expires_at: Option<chrono::DateTime<chrono::Utc>>,
    /// 报价时固化的特征快照与计算依据（JSONB）；普通广告为 `{}`。
    #[serde(default)]
    pub quote_snapshot: serde_json::Value,
    pub title: String,
    pub target_url: String,
    pub keyword: String,
    pub content: String,
    pub match_mode: String,
    pub is_nsfw: bool,
    pub revenue_share_bps: i32,
    pub status: String,
    pub review_note: String,
    pub reviewed_at: Option<chrono::DateTime<chrono::Utc>>,
    pub starts_at: Option<chrono::DateTime<chrono::Utc>>,
    pub ends_at: Option<chrono::DateTime<chrono::Utc>>,
    pub delivered_at: Option<chrono::DateTime<chrono::Utc>>,
    pub delivery_message_id: Option<i64>,
    pub delivery_error: String,
    pub refunded_at: Option<chrono::DateTime<chrono::Utc>>,
    pub created_at: Option<chrono::DateTime<chrono::Utc>>,
    pub updated_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl AdOrder {
    pub fn is_external(&self) -> bool {
        ad_kind_is_external(&self.kind)
    }
    pub fn is_live(&self) -> bool {
        matches!(
            self.status.as_str(),
            "dispatching" | "delivery_issue" | "active"
        )
    }
    pub fn refund_cents(&self) -> i64 {
        self.price_cents.max(0)
    }
}

pub const AD_ORDER_PENDING_PAYMENT: &str = "pending_payment";
pub const AD_ORDER_PENDING_REVIEW: &str = "pending_review";
pub const AD_ORDER_DISPATCHING: &str = "dispatching";
pub const AD_ORDER_DELIVERY_ISSUE: &str = "delivery_issue";
pub const AD_ORDER_ACTIVE: &str = "active";
pub const AD_ORDER_COMPLETED: &str = "completed";
pub const AD_ORDER_REJECTED: &str = "rejected";
pub const AD_ORDER_REFUNDED: &str = "refunded";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AdRevenueCandidate {
    pub order_id: i64,
    pub slot_id: i64,
    pub slot_name: String,
    pub target_chat: String,
    pub beneficiary_uid: i64,
    pub price_cents: i64,
    pub revenue_share_bps: i32,
}

impl AdRevenueCandidate {
    pub fn revenue_cents(&self) -> i64 {
        if self.price_cents <= 0 || self.revenue_share_bps <= 0 {
            return 0;
        }
        (self
            .price_cents
            .saturating_mul(self.revenue_share_bps as i64))
            / 10_000
    }
}

/// 校验订单创建输入（slot 已由存储层读取并锁定）。
pub fn validate_ad_order_draft(slot: &AdSlot, draft: &AdOrderDraft) -> Result<()> {
    let bad = |msg: &str| Err(SousouError::Config(format!("ad_order: {msg}")));
    let title = draft.title.trim();
    let url = draft.target_url.trim();
    if title.is_empty() || title.chars().count() > 80 {
        return bad("标题必填且不超过 80 字");
    }
    let is_keyword_rank = slot.kind == AD_KIND_KEYWORD_RANK;
    if is_keyword_rank {
        let rank = draft
            .rank_position
            .ok_or_else(|| SousouError::Config("ad_order: 关键词排名必须选择 1–10 名次".into()))?;
        if !(1..=AD_KEYWORD_RANK_COUNT).contains(&rank) {
            return bad("关键词排名名次须为 1–10");
        }
        if keyword_rank_price_cents(slot, rank).is_none() {
            return bad("关键词排名价格未配置");
        }
        if draft.quoted_price_cents.is_some_and(|p| p < 0) {
            return bad("关键词排名报价不能为负");
        }
    } else if draft.rank_position.is_some() {
        return bad("只有关键词排名订单可以填写名次");
    } else if draft.quoted_price_cents.is_some() {
        return bad("只有关键词排名订单可以提交报价");
    }
    // 关键词排名报价订单先落价格与名次快照，创意沿用 ad_orders 字段并在支付后/审核前补全；
    // 其它广告位仍要求完整标题与合法链接。
    if !url.is_empty() {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return bad("链接必须以 http:// 或 https:// 开头");
        }
        if url.chars().count() > 500 {
            return bad("链接过长");
        }
        if url
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '<' | '>' | '\''))
        {
            return bad("链接包含非法字符");
        }
    } else if !is_keyword_rank {
        return bad("链接必须以 http:// 或 https:// 开头");
    }
    if draft.content.chars().count() > 1000 {
        return bad("文案不超过 1000 字");
    }
    let keyword = draft.keyword.trim();
    if ad_kind_requires_keyword(&slot.kind) && keyword.is_empty() {
        return bad("该广告位必须填写关键词/品牌词");
    }
    if keyword.chars().count() > 80 {
        return bad("关键词不超过 80 字");
    }
    if ad_kind_is_external(&slot.kind) {
        let target = if draft.target_chat.trim().is_empty() {
            slot.target_chat.trim()
        } else {
            draft.target_chat.trim()
        };
        if target.is_empty() {
            return bad("群组/频道广告必须指定目标群 ID 或 @频道名");
        }
        if target.chars().count() > 64 {
            return bad("目标地址过长");
        }
        if !ad_target_chat_valid(target) {
            return bad("目标地址须为数字群 ID 或 @频道/群组用户名");
        }
    }
    let mode = if draft.match_mode.trim().is_empty() {
        "broad"
    } else {
        draft.match_mode.trim()
    };
    if !matches!(mode, "broad" | "exact") {
        return bad("匹配模式只能是 broad 或 exact");
    }
    Ok(())
}

/// 校验已有订单的创意编辑输入（支付后/审核前复用 `ad_orders` 的 title/target_url/content）。
pub fn validate_ad_order_creative(title: &str, target_url: &str, content: &str) -> Result<()> {
    let bad = |msg: &str| Err(SousouError::Config(format!("ad_order: {msg}")));
    let title = title.trim();
    let url = target_url.trim();
    if title.is_empty() || title.chars().count() > 80 {
        return bad("标题必填且不超过 80 字");
    }
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return bad("链接必须以 http:// 或 https:// 开头");
    }
    if url.chars().count() > 500 {
        return bad("链接过长");
    }
    if url
        .chars()
        .any(|c| c.is_whitespace() || matches!(c, '"' | '<' | '>' | '\''))
    {
        return bad("链接包含非法字符");
    }
    if content.chars().count() > 1000 {
        return bad("文案不超过 1000 字");
    }
    Ok(())
}

/// 广告收益分账：把已激活/已完成的频道/群组广告订单，按 `revenue_share_bps`
/// 通过统一收益引擎写入 `channel_revenue`（幂等键 `adrev:order:{id}`）。
pub async fn settle_ad_revenues(
    storage: &dyn StorageRepository,
    now: DateTime<Utc>,
) -> Result<(u64, i64)> {
    let day = beijing_day(now);
    let mut credited = 0u64;
    let mut credited_cents = 0i64;
    for c in storage.list_ad_revenue_candidates().await? {
        let amount = c.revenue_cents();
        if amount <= 0 || c.beneficiary_uid <= 0 {
            continue;
        }
        let req = EarningCreditRequest {
            beneficiary_uid: c.beneficiary_uid,
            amount_cents: amount,
            tx_kind: TX_KIND_CHANNEL_REVENUE.to_string(),
            tx_id: format!("adrev:order:{}", c.order_id),
            memo: format!("广告位 {} 订单 #{} 分成", c.slot_name, c.order_id),
            source_ref: format!("adslot:{}:order:{}", c.slot_id, c.order_id),
            earning_day: Some(day),
            user_daily_cap_cents: None,
            user_lifetime_cap_cents: None,
            global_daily_cap_cents: None,
        };
        if storage.credit_earning(&req).await? == EarningCreditOutcome::Credited {
            credited += 1;
            credited_cents += amount;
        }
    }
    Ok((credited, credited_cents))
}

/// `settle_ad_revenues` 便捷入口（无需调用方引入 chrono）。
pub async fn settle_ad_revenues_now(storage: &dyn StorageRepository) -> Result<(u64, i64)> {
    settle_ad_revenues(storage, Utc::now()).await
}

/// 广告投放生命周期维护：到期订单收尾并停用对应搜索投放影子。
pub async fn expire_ad_orders(storage: &dyn StorageRepository) -> Result<u64> {
    storage.expire_ad_orders(Utc::now()).await
}

/// 订单状态唯一目录（后台筛选/前端标签均由该处投影）。
pub const AD_ORDER_STATUS_OPTIONS: &[(&str, &str)] = &[
    (AD_ORDER_PENDING_PAYMENT, "待支付"),
    (AD_ORDER_PENDING_REVIEW, "待审核"),
    (AD_ORDER_DISPATCHING, "待投放"),
    (AD_ORDER_DELIVERY_ISSUE, "投放异常"),
    (AD_ORDER_ACTIVE, "投放中"),
    (AD_ORDER_COMPLETED, "已结束"),
    (AD_ORDER_REJECTED, "已驳回"),
    (AD_ORDER_REFUNDED, "已退款"),
];

pub fn ad_order_status_label(status: &str) -> &'static str {
    AD_ORDER_STATUS_OPTIONS
        .iter()
        .find(|(value, _)| *value == status)
        .map(|(_, label)| *label)
        .unwrap_or("未知状态")
}

/// 与迁移 0041 初始种子一致的 6 类默认广告位（MemoryStorage 启动时使用；初始关闭）。
pub fn default_ad_slots() -> Vec<AdSlot> {
    let rows: [(&str, &str, &str, &str, i64, i32, i32); 6] = [
        (
            "keyword_rank",
            "关键词排名广告",
            AD_KIND_KEYWORD_RANK,
            "按关键词排名展示的搜索广告",
            1000,
            30,
            20,
        ),
        (
            "brand_cert",
            "品牌认证广告",
            AD_KIND_BRAND_CERT,
            "品牌词泛匹配展示的认证广告",
            50000,
            90,
            5,
        ),
        (
            "search_top_carousel",
            "搜索结果顶部轮播广告",
            AD_KIND_SEARCH_TOP_CAROUSEL,
            "搜索结果顶部轮播展示",
            5000,
            7,
            3,
        ),
        (
            "search_bottom_button",
            "搜索结果底部按钮广告",
            AD_KIND_SEARCH_BOTTOM_BUTTON,
            "搜索结果底部按钮展示",
            3000,
            7,
            3,
        ),
        (
            "group_pinned_carousel",
            "群组置顶轮播广告",
            AD_KIND_GROUP_PINNED_CAROUSEL,
            "在目标群组置顶展示，群主按比例分成",
            2000,
            7,
            1,
        ),
        (
            "channel_ad",
            "频道广告",
            AD_KIND_CHANNEL_AD,
            "在目标频道投放展示，频道主按比例分成",
            2000,
            7,
            3,
        ),
    ];
    rows.into_iter()
        .enumerate()
        .map(|(i, (key, name, kind, desc, price, days, cap))| AdSlot {
            id: (i + 1) as i64,
            slot_key: key.into(),
            name: name.into(),
            kind: kind.into(),
            description: desc.into(),
            price_cents: price,
            duration_days: days,
            capacity: cap,
            target_chat: String::new(),
            revenue_share_bps: 0,
            rank_prices_cents: Vec::new(),
            enabled: false,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot() -> AdSlot {
        AdSlot {
            id: 1,
            slot_key: "keyword_rank".into(),
            name: "关键词排名".into(),
            kind: AD_KIND_KEYWORD_RANK.into(),
            description: String::new(),
            price_cents: 1000,
            duration_days: 7,
            capacity: 3,
            target_chat: String::new(),
            revenue_share_bps: 0,
            rank_prices_cents: Vec::new(),
            enabled: true,
        }
    }

    #[test]
    fn kind_catalog_is_six_and_maps_to_serving_placements() {
        assert_eq!(AD_KIND_OPTIONS.len(), 6);
        assert_eq!(ad_placement_for_kind(AD_KIND_KEYWORD_RANK), None);
        assert_eq!(ad_placement_for_kind(AD_KIND_BRAND_CERT), Some("brand"));
        assert_eq!(
            ad_placement_for_kind(AD_KIND_SEARCH_TOP_CAROUSEL),
            Some("search_top")
        );
        assert_eq!(
            ad_placement_for_kind(AD_KIND_SEARCH_BOTTOM_BUTTON),
            Some("button_sponsor")
        );
        assert_eq!(ad_placement_for_kind(AD_KIND_GROUP_PINNED_CAROUSEL), None);
        assert!(ad_kind_is_external(AD_KIND_CHANNEL_AD));
    }

    #[test]
    fn validates_slots_and_drafts() {
        assert!(validate_ad_slot(&slot()).is_ok());
        let mut bad = slot();
        bad.enabled = true;
        bad.kind = AD_KIND_CHANNEL_AD.into();
        bad.target_chat.clear();
        assert!(validate_ad_slot(&bad).is_err());

        let draft = AdOrderDraft {
            slot_id: 1,
            title: "标题".into(),
            target_url: "https://t.me/example".into(),
            keyword: "关键词".into(),
            rank_position: Some(1),
            ..Default::default()
        };
        assert!(validate_ad_order_draft(&slot(), &draft).is_ok());
        let no_kw = AdOrderDraft {
            keyword: String::new(),
            ..draft.clone()
        };
        assert!(validate_ad_order_draft(&slot(), &no_kw).is_err());
        let no_rank = AdOrderDraft {
            rank_position: None,
            ..draft
        };
        assert!(validate_ad_order_draft(&slot(), &no_rank).is_err());

        let mut ladder = slot();
        ladder.rank_prices_cents = vec![100, 200];
        assert!(validate_ad_slot(&ladder).is_err());
        ladder.rank_prices_cents = (1..=10).map(|n| n * 100).collect();
        assert!(validate_ad_slot(&ladder).is_ok());
        assert_eq!(keyword_rank_price_cents(&ladder, 3), Some(300));
    }

    #[test]
    fn keyword_capacity_scope_and_external_target_validation() {
        assert!(!ad_capacity_scoped_by_keyword(AD_KIND_KEYWORD_RANK, "alpha"));
        assert!(!ad_capacity_scoped_by_keyword(AD_KIND_KEYWORD_RANK, " "));
        assert!(!ad_capacity_scoped_by_keyword(AD_KIND_CHANNEL_AD, "alpha"));

        let mut ext = slot();
        ext.kind = AD_KIND_CHANNEL_AD.into();
        ext.target_chat = "-100123456".into();
        let mut draft = AdOrderDraft {
            slot_id: ext.id,
            title: "广告".into(),
            target_url: "https://t.me/example".into(),
            ..Default::default()
        };
        assert!(validate_ad_order_draft(&ext, &draft).is_ok());
        draft.target_chat = "not-a-chat".into();
        assert!(validate_ad_order_draft(&ext, &draft).is_err());
    }

    #[test]
    fn revenue_share_rounds_down_to_cents() {
        let c = AdRevenueCandidate {
            order_id: 1,
            slot_id: 1,
            slot_name: "x".into(),
            target_chat: "-1001".into(),
            beneficiary_uid: 2,
            price_cents: 999,
            revenue_share_bps: 3_333,
        };
        assert_eq!(c.revenue_cents(), 332);
    }
}
