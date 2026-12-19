//! 关键词排名广告：关键词 × 名次(1–10) 的库存、报价与到期提醒视图。
//!
//! 复用 `ad_slots`（产品/名次价格台架）与 `ad_orders`（待支付→待审核→投放）作为唯一模型；
//! 本模块只读聚合名次占用、搜索次数与提醒订阅，不建立平行订单或投放表。

use crate::ads::*;
use crate::keyword::normalize_keyword;
use crate::error::{Result, SousouError};
use crate::models::HotWindow;
use crate::traits::StorageRepository;
use chrono::{DateTime, Duration, Utc};
use std::collections::{HashMap, HashSet};

/// 关键词排名报价：价格 + 计算时特征快照 + 来源，创建订单时原样固化到 `quote_snapshot`。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct KeywordRankQuote {
    pub keyword_norm: String,
    pub rank: i32,
    pub price_cents: i64,
    pub duration_days: i32,
    pub pricing_source: String,
    /// 报价所属北京时间自然日；同一天内使用同一份“当日之前 7 日”窗口。
    pub pricing_day: String,
    pub computed_at: DateTime<Utc>,
    pub snapshot: KeywordTrafficSnapshot,
}

/// 关键词排名唯一报价函数。定价公式尚未校准前只读广告位配置台架，
/// 同时把统一特征快照一并带入报价，便于后续替换模型与审计。
pub fn quote_keyword_rank(
    slot: &AdSlot,
    rank: i32,
    snapshot: &KeywordTrafficSnapshot,
    now: DateTime<Utc>,
) -> Result<KeywordRankQuote> {
    if slot.kind != AD_KIND_KEYWORD_RANK {
        return Err(SousouError::Config(
            "ad_slot: 不是关键词排名广告位".into(),
        ));
    }
    let price_cents = keyword_rank_price_cents(slot, rank)
        .ok_or_else(|| SousouError::Config("ad_order: 关键词排名价格未配置".into()))?;
    let pricing_source = if slot.rank_prices_cents.is_empty() {
        "base_price"
    } else {
        "rank_price_ladder"
    };
    Ok(KeywordRankQuote {
        keyword_norm: normalize_keyword(&snapshot.keyword_norm),
        rank,
        price_cents,
        duration_days: slot.duration_days,
        pricing_source: pricing_source.to_string(),
        pricing_day: crate::keyword::pricing_day_label(now),
        computed_at: now,
        snapshot: snapshot.clone(),
    })
}

#[derive(Debug, Clone)]
pub struct KeywordRankEntry {
    pub rank: i32,
    pub price_cents: i64,
    pub occupied: bool,
    pub pending_review: bool,
    pub expires_at: Option<DateTime<Utc>>,
    pub reminder_subscribed: bool,
    pub reminder_count: i64,
}

#[derive(Debug, Clone)]
pub struct KeywordRankBoard {
    pub keyword: String,
    pub category_name: Option<String>,
    pub slot_id: i64,
    pub duration_days: i32,
    pub yesterday_searches: i64,
    pub day_before_searches: i64,
    pub seven_day_searches: i64,
    pub occupied_count: usize,
    pub reminder_count: i64,
    pub snapshot: KeywordTrafficSnapshot,
    pub ranks: Vec<KeywordRankEntry>,
    /// 同命中分类的热门关键词（真实搜索次数排序；不是受众重叠推荐算法）。
    pub related: Vec<(String, i64)>,
}

/// 关键词排名的唯一产品位（`ad_slots.kind = keyword_rank`，取最早创建的一条）。
pub async fn primary_keyword_rank_slot(storage: &dyn StorageRepository) -> Result<Option<AdSlot>> {
    let slots = storage.list_ad_slots(true).await?;
    Ok(slots
        .into_iter()
        .filter(|s| s.kind == AD_KIND_KEYWORD_RANK)
        .min_by_key(|s| s.id))
}

/// 组装 `/key <keyword>` 页面所需的全部实时数据。
pub async fn build_keyword_rank_board(
    storage: &dyn StorageRepository,
    slot: &AdSlot,
    keyword: &str,
    viewer_uid: Option<i64>,
    now: DateTime<Utc>,
) -> Result<KeywordRankBoard> {
    if slot.kind != AD_KIND_KEYWORD_RANK {
        return Err(SousouError::Config("ad_slot: 不是关键词排名广告位".into()));
    }
    let keyword = keyword.trim();
    let keyword_norm = normalize_keyword(keyword);
    if keyword_norm.is_empty() {
        return Err(SousouError::Config("关键词不能为空".into()));
    }
    let snapshot = storage
        .keyword_traffic_snapshot(&keyword_norm, AD_KEYWORD_RANK_COUNT, now)
        .await
        .unwrap_or_else(|_| KeywordTrafficSnapshot::empty(&keyword_norm, AD_KEYWORD_RANK_COUNT, now));

    let orders = storage
        .list_ad_orders_for_keyword(AD_KIND_KEYWORD_RANK, keyword, 500)
        .await?;
    let mut occupied_by_rank: HashMap<i32, &AdOrder> = HashMap::new();
    for o in &orders {
        let Some(rank) = o.rank_position else { continue };
        let active = o.status == AD_ORDER_ACTIVE && o.ends_at.is_some_and(|e| e > now);
        let pending = o.status == AD_ORDER_PENDING_REVIEW;
        if !active && !pending {
            continue;
        }
        match occupied_by_rank.get(&rank) {
            Some(prev) if prev.status == AD_ORDER_ACTIVE && pending => {}
            _ => {
                occupied_by_rank.insert(rank, o);
            }
        }
    }

    let viewer_reminders: HashSet<String> = match viewer_uid.filter(|u| *u > 0) {
        Some(uid) => storage
            .list_ad_inventory_reminders(uid)
            .await
            .unwrap_or_default()
            .into_iter()
            .collect(),
        None => HashSet::new(),
    };

    let mut ranks = Vec::with_capacity(AD_KEYWORD_RANK_COUNT as usize);
    let mut occupied_count = 0usize;
    let mut reminder_count = 0i64;
    for rank in 1..=AD_KEYWORD_RANK_COUNT {
        let key = keyword_rank_inventory_key(keyword, rank);
        let count = storage
            .count_ad_inventory_reminders(&key)
            .await
            .unwrap_or(0);
        reminder_count += count;
        let occ = occupied_by_rank.get(&rank).copied();
        if occ.is_some() {
            occupied_count += 1;
        }
        let quoted_price = quote_keyword_rank(slot, rank, &snapshot, now)
            .map(|q| q.price_cents)
            .unwrap_or_else(|_| keyword_rank_price_cents(slot, rank).unwrap_or(slot.price_cents));
        ranks.push(KeywordRankEntry {
            rank,
            price_cents: quoted_price,
            occupied: occ.is_some(),
            pending_review: occ.is_some_and(|o| o.status == AD_ORDER_PENDING_REVIEW),
            expires_at: occ.and_then(|o| o.ends_at),
            reminder_subscribed: viewer_reminders.contains(&key),
            reminder_count: count,
        });
    }

    let (w0, w1) = HotWindow::SevenDays.range(now);
    let yesterday_searches = snapshot.yesterday_searches;
    let day_before_searches = snapshot.day_before_searches;
    let seven_day_searches = snapshot.seven_day_searches;

    let meta = storage.list_hot_keyword_meta(5000).await.unwrap_or_default();
    let category_id = meta
        .iter()
        .find(|m| m.keyword.eq_ignore_ascii_case(keyword))
        .and_then(|m| m.category_id);
    let category_name = match category_id {
        Some(id) => storage
            .list_hot_categories()
            .await
            .unwrap_or_default()
            .into_iter()
            .find(|c| c.id == id)
            .map(|c| c.name),
        None => None,
    };
    let related = match category_id {
        Some(cat_id) => {
            let mut rows: Vec<(String, i64)> = storage
                .hot_keywords(w0, w1, 500)
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|(kw, _)| kw.eq_ignore_ascii_case(keyword) == false)
                .filter(|(kw, _)| {
                    meta.iter().any(|m| {
                        m.keyword.eq_ignore_ascii_case(kw)
                            && m.enabled
                            && m.category_id == Some(cat_id)
                    })
                })
                .collect();
            rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            rows.truncate(6);
            rows
        }
        None => Vec::new(),
    };

    Ok(KeywordRankBoard {
        keyword: keyword.to_string(),
        category_name,
        slot_id: slot.id,
        duration_days: slot.duration_days,
        yesterday_searches,
        day_before_searches,
        seven_day_searches,
        occupied_count,
        reminder_count,
        snapshot,
        ranks,
        related,
    })
}

/// 为可用名次创建/复用 24h 锁价待支付订单（幂等：同用户在有效期内复用同一待支付订单）。
pub async fn quote_keyword_rank_order(
    storage: &dyn StorageRepository,
    slot: &AdSlot,
    owner_tg_uid: i64,
    keyword: &str,
    rank: i32,
    now: DateTime<Utc>,
) -> Result<AdOrder> {
    if !slot.enabled {
        return Err(SousouError::Config("关键词排名广告暂未开放".into()));
    }
    if slot.kind != AD_KIND_KEYWORD_RANK || !(1..=AD_KEYWORD_RANK_COUNT).contains(&rank) {
        return Err(SousouError::Config("关键词排名名次无效".into()));
    }
    let keyword = keyword.trim();
    let keyword_norm = normalize_keyword(keyword);
    if keyword_norm.is_empty() {
        return Err(SousouError::Config("关键词不能为空".into()));
    }
    let existing = storage
        .list_ad_orders_for_keyword(AD_KIND_KEYWORD_RANK, keyword, 500)
        .await?;
    if let Some(order) = existing.into_iter().find(|o| {
        o.owner_tg_uid == owner_tg_uid
            && o.slot_id == slot.id
            && o.rank_position == Some(rank)
            && o.status == AD_ORDER_PENDING_PAYMENT
            && o.quote_expires_at.is_some_and(|until| until > now)
    }) {
        return Ok(order);
    }
    let snapshot = storage
        .keyword_traffic_snapshot(&keyword_norm, AD_KEYWORD_RANK_COUNT, now)
        .await?;
    let quote = quote_keyword_rank(slot, rank, &snapshot, now)?;
    let display_kw: String = keyword.chars().take(50).collect();
    let draft = AdOrderDraft {
        slot_id: slot.id,
        request_key: format!(
            "kwrank:{}:{}:{}:{}",
            owner_tg_uid,
            keyword_norm,
            rank,
            now.timestamp_millis()
        ),
        title: format!("关键词排名 · {} 第{}名", display_kw, rank),
        target_url: String::new(),
        keyword: keyword.to_string(),
        content: String::new(),
        match_mode: "broad".to_string(),
        is_nsfw: false,
        target_chat: String::new(),
        rank_position: Some(rank),
        quoted_price_cents: Some(quote.price_cents),
        quote_snapshot: Some(serde_json::to_value(&quote).unwrap_or_default()),
    };
    storage.create_ad_order(owner_tg_uid, &draft).await
}

pub async fn set_keyword_rank_reminder(
    storage: &dyn StorageRepository,
    owner_tg_uid: i64,
    keyword: &str,
    rank: i32,
    subscribed: bool,
) -> Result<()> {
    if !(1..=AD_KEYWORD_RANK_COUNT).contains(&rank) {
        return Err(SousouError::Config("关键词排名名次无效".into()));
    }
    let key = keyword_rank_inventory_key(keyword, rank);
    storage
        .set_ad_inventory_reminder(owner_tg_uid, &key, subscribed)
        .await
}

/// 7 天内到期的关键词排名订单（用于关键词广告首页「7天内到期」视图）。
pub async fn expiring_keyword_rank_orders(
    storage: &dyn StorageRepository,
    now: DateTime<Utc>,
    days: i64,
) -> Result<Vec<AdOrder>> {
    let until = now + Duration::days(days.clamp(1, 31));
    let mut rows: Vec<AdOrder> = storage
        .list_ad_orders(Some(AD_ORDER_ACTIVE), None, 1000)
        .await?
        .into_iter()
        .filter(|o| {
            o.kind == AD_KIND_KEYWORD_RANK
                && o.ends_at.is_some_and(|e| e > now && e <= until)
        })
        .collect();
    rows.sort_by_key(|o| o.ends_at);
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rank_price_falls_back_to_slot_price_or_uses_ladder() {
        let mut slot = default_ad_slots()
            .into_iter()
            .find(|s| s.kind == AD_KIND_KEYWORD_RANK)
            .unwrap();
        assert_eq!(keyword_rank_price_cents(&slot, 1), Some(slot.price_cents));
        slot.rank_prices_cents = (0..10).map(|i| 1000 + i * 100).collect();
        assert_eq!(keyword_rank_price_cents(&slot, 2), Some(1100));
        assert_eq!(keyword_rank_price_cents(&slot, 0), None);
    }

    #[test]
    fn inventory_key_normalizes_keyword() {
        assert_eq!(
            keyword_rank_inventory_key("  Alpha ", 3),
            "keyword_rank:alpha:3"
        );
    }
}
