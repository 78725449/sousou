//! 每日日报（Daily Digest）：复用统一事件流 + 通知层（bot_jobs / notify_templates）的 Consumer。
//!
//! 不新建调度器/模板库：日报内容由这里从热词/榜单/推荐生成，投递走 `bot_jobs(job_kind = "notify")`，
//! 模板 key = `daily_digest`（可在系统设置页编辑），去重键 = `digest:<uid>:<YYYY-MM-DD>`。

use crate::discovery::{
    load_discovery_profile, load_tier_quotas, select_slots, DiscoverySessionCursor,
    RecommendationCandidate,
};
use crate::product_pipeline::{ProductPipelineConfig, ProductPipelineReport, ProductSurface};
use crate::notify::{enqueue_notify_event_at, NotifyDecision, NotifyEvent};
use crate::traits::StorageRepository;
use crate::traffic::{
    ActorContext, AttributionLevel, ChatKind, EntryKind, IdentitySource, MintRequest, TrafficEvent,
    TrafficLinkBuilder, TrafficPurpose, TrafficRef, TRAFFIC_EVENT_CLICK, TRAFFIC_EVENT_SERVED,
};
use chrono::{DateTime, Datelike, Timelike, Utc};
use std::collections::HashMap;

/// 日报数据（生成后直接作为 notify 模板变量）。
/// 日报推荐项的可点击元数据（用于生成带追踪的日报按钮）。
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct DigestRecommendation {
    pub title: String,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub peer_id: Option<i64>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub member_count: i64,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct DailyDigest {
    pub uid: i64,
    pub day: String,
    pub hot_keywords: Vec<String>,
    pub new_ranked: Vec<String>,
    pub recommended: Vec<String>,
    #[serde(default)]
    pub recommended_items: Vec<DigestRecommendation>,
    #[serde(default)]
    pub report: ProductPipelineReport,
}

/// 由各来源生成某个用户的日报内容（不发送）。
pub async fn build_daily_digest(
    storage: &dyn StorageRepository,
    uid: i64,
    now: DateTime<Utc>,
) -> DailyDigest {
    let day = crate::earning::beijing_day(now).format("%Y-%m-%d").to_string();

    // 热词：近 24h 热搜 top 6（取最近窗口）
    let hot_rows = storage
        .hot_keywords(now - chrono::Duration::hours(24), now, 6)
        .await
        .unwrap_or_default();
    let hot_keywords: Vec<String> = hot_rows.into_iter().map(|(k, _)| k).collect();

    // 新上榜：新秀榜快照前 4 条（没有快照则跳过）
    let mut new_ranked: Vec<String> = Vec::new();
    if let Ok(Some(snap)) = storage.get_ranking_snapshot("newcomer").await {
        if let Some(items) = snap.items.as_array() {
            for item in items.iter().take(4) {
                if let Some(title) = item.get("title").and_then(|v| v.as_str()) {
                    if !title.trim().is_empty() {
                        new_ranked.push(title.trim().to_string());
                    }
                }
            }
        }
    }

    // 推荐：频道榜快照实体按用户画像走 DiscoveryEngine（换一批的已看疲劳不参与日报）
    let profile = load_discovery_profile(storage, uid).await;
    let mut candidates: Vec<RecommendationCandidate> = Vec::new();
    let mut rec_meta: HashMap<String, DigestRecommendation> = HashMap::new();
    for (key, source) in [("channel", "ranking_channel"), ("group", "ranking_group")] {
        if let Ok(Some(snap)) = storage.get_ranking_snapshot(key).await {
            if let Some(items) = snap.items.as_array() {
                for (idx, item) in items.iter().take(20).enumerate() {
                    let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
                    if title.is_empty() {
                        continue;
                    }
                    let tier = item
                        .get("tier")
                        .and_then(|v| v.as_str())
                        .map(crate::discovery::EntityTier::from_tier_str);
                    let stable_key = format!("entity:{key}:{title}");
                    let username = item
                        .get("username")
                        .and_then(|v| v.as_str())
                        .map(|s| s.trim().trim_start_matches('@').to_string())
                        .filter(|s| !s.is_empty());
                    let peer_id = item.get("peer_id").and_then(|v| v.as_i64());
                    rec_meta.insert(
                        stable_key.clone(),
                        DigestRecommendation {
                            title: title.to_string(),
                            username,
                            peer_id,
                            kind: item.get("peer_type").and_then(|v| v.as_str()).map(str::to_string),
                            member_count: item.get("member_count").and_then(|v| v.as_i64()).unwrap_or(0),
                        },
                    );
                    candidates.push(RecommendationCandidate {
                        stable_key,
                        source: source.to_string(),
                        kind: "entity".to_string(),
                        title: title.to_string(),
                        subtitle: None,
                        tier,
                        base_score: (20 - idx) as f64 * 0.05,
                        category: None,
                        peer_id,
                    });
                }
            }
        }
    }
    let candidate_count = candidates.len();
    let slot_cfg = ProductPipelineConfig::daily_digest(load_tier_quotas(storage).await);
    let picked = select_slots(
        candidates,
        &profile,
        &DiscoverySessionCursor {
            surface: ProductSurface::DailyDigest.as_str().to_string(),
            ..Default::default()
        },
        &slot_cfg,
    );
    let picked: Vec<RecommendationCandidate> = picked.into_iter().take(4).collect();
    let report = ProductPipelineReport::healthy(ProductSurface::DailyDigest).with_stage(
        "slot",
        candidate_count,
        picked.len(),
        0,
    );
    let recommended: Vec<String> = picked.iter().map(|c| c.title.clone()).collect();
    let recommended_items: Vec<DigestRecommendation> = picked
        .iter()
        .filter_map(|c| rec_meta.get(&c.stable_key).cloned())
        .collect();

    DailyDigest {
        uid,
        day,
        hot_keywords,
        new_ranked,
        recommended,
        recommended_items,
        report,
    }
}

/// 把日报内容转成 notify 模板变量（`daily_digest` 模板的 4 个变量）。
pub fn digest_notify_vars(digest: &DailyDigest) -> serde_json::Value {
    fn lines(items: &[String]) -> String {
        if items.is_empty() {
            "—".to_string()
        } else {
            items
                .iter()
                .enumerate()
                .map(|(i, t)| format!("{}. {}", i + 1, t))
                .collect::<Vec<_>>()
                .join("\n")
        }
    }
    serde_json::json!({
        "日期": digest.day,
        "热词": lines(&digest.hot_keywords),
        "新上榜": lines(&digest.new_ranked),
        "推荐": lines(&digest.recommended),
    })
}

fn truncate_digest_button(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.trim().chars().collect();
    if chars.len() <= max_chars {
        chars.into_iter().collect()
    } else {
        let mut out: String = chars.into_iter().take(max_chars).collect();
        out.push('…');
        out
    }
}

async fn resolve_digest_bot_id(storage: &dyn StorageRepository, bot_username: &str) -> i64 {
    let key = bot_username.trim().trim_start_matches('@').to_ascii_lowercase();
    if key.is_empty() {
        return 0;
    }
    storage
        .list_bot_instances()
        .await
        .unwrap_or_default()
        .into_iter()
        .find(|b| {
            b.bot_username
                .trim()
                .trim_start_matches('@')
                .eq_ignore_ascii_case(&key)
        })
        .and_then(|b| b.bot_id)
        .unwrap_or(0)
}

/// 生成日报可点击按钮：热词 → 搜索深链；推荐频道/群组 → 日报承接卡深链。
/// 每个按钮都是 traffic_tokens 令牌，点击后由 /start 记录 bot_start + click，并复用既有搜索/承接页面。
async fn build_digest_buttons(
    storage: &dyn StorageRepository,
    bot_username: &str,
    bot_id: i64,
    uid: i64,
    digest: &DailyDigest,
) -> Option<serde_json::Value> {
    let builder = TrafficLinkBuilder::live(storage, bot_id, bot_username, None);
    let actor = ActorContext {
        tg_user_id: Some(uid),
        identity_source: IdentitySource::BotApi,
        bot_id,
        bot_username: bot_username.to_string(),
        chat_id: None,
        chat_type: ChatKind::Private,
        entry_kind: EntryKind::DeepLink,
        display_name: String::new(),
    };
    let trace = TrafficRef::default();
    let mut rows: Vec<Vec<serde_json::Value>> = Vec::new();
    let mut row: Vec<serde_json::Value> = Vec::new();

    for keyword in digest
        .hot_keywords
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .take(6)
    {
        let meta = serde_json::json!({
            "surface": "daily_digest",
            "placement": "digest_hot",
            "keyword": keyword,
        });
        let Ok(token) = builder
            .mint_token(&MintRequest {
                actor: &actor,
                trace: &trace,
                purpose: TrafficPurpose::SearchIntent,
                target_kind: "digest_keyword",
                target_ref: keyword,
                target_url: keyword,
                entry_kind: EntryKind::DeepLink,
                meta,
            })
            .await
        else {
            continue;
        };
        let Some(url) = builder.telegram_start_link(&token.token) else {
            continue;
        };
        row.push(serde_json::json!([
            format!("🔍 {}", truncate_digest_button(keyword, 18)),
            url
        ]));
        if row.len() == 2 {
            rows.push(std::mem::take(&mut row));
        }
    }
    if !row.is_empty() {
        rows.push(std::mem::take(&mut row));
    }

    for rec in digest
        .recommended_items
        .iter()
        .filter(|r| r.username.as_deref().is_some_and(|u| !u.trim().is_empty()))
        .take(4)
    {
        let username = rec
            .username
            .as_deref()
            .unwrap_or("")
            .trim()
            .trim_start_matches('@');
        let target_url = format!("https://t.me/{username}");
        let kind = match rec.kind.as_deref().unwrap_or("channel").to_ascii_lowercase().as_str() {
            "group" | "supergroup" | "forum" => "group",
            _ => "channel",
        };
        let meta = serde_json::json!({
            "surface": "daily_digest",
            "placement": "digest_recommended",
            "title": rec.title,
            "kind": kind,
            "member_count": rec.member_count,
            "source_title": "每日日报",
            "target_url": target_url,
        });
        let target_ref = rec
            .peer_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| username.to_string());
        let Ok(token) = builder
            .mint_token(&MintRequest {
                actor: &actor,
                trace: &trace,
                purpose: TrafficPurpose::DailyDigest,
                target_kind: "digest_peer",
                target_ref: &target_ref,
                target_url: &target_url,
                entry_kind: EntryKind::DeepLink,
                meta,
            })
            .await
        else {
            continue;
        };
        let Some(url) = builder.telegram_start_link(&token.token) else {
            continue;
        };
        let icon = if kind == "group" { "👥" } else { "📢" };
        row.push(serde_json::json!([
            format!("{} {}", icon, truncate_digest_button(&rec.title, 18)),
            url
        ]));
        if row.len() == 2 {
            rows.push(std::mem::take(&mut row));
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }

    if rows.is_empty() {
        None
    } else {
        Some(serde_json::Value::Array(
            rows.into_iter()
                .map(|r| serde_json::Value::Array(r))
                .collect(),
        ))
    }
}

async fn enqueue_daily_digest_for(
    storage: &dyn StorageRepository,
    bot_username: &str,
    bot_id: i64,
    uid: i64,
    now: DateTime<Utc>,
) -> bool {
    let digest = build_daily_digest(storage, uid, now).await;
    let vars = digest_notify_vars(&digest);
    let buttons = build_digest_buttons(storage, bot_username, bot_id, uid, &digest).await;
    let dedupe = format!("digest:{uid}:{}", digest.day);
    let event = NotifyEvent::new("daily_digest", vars, dedupe).with_buttons(buttons);
    let queued = matches!(
        enqueue_notify_event_at(storage, bot_username, uid, &event, now).await,
        Ok(NotifyDecision::Queued { .. })
    );
    if queued {
        // 日报 served 层：入队即记一次投递意图（按用户+日去重）；点击回写需要 Telegram 侧能力，后续再补。
        let now_utc = chrono::Utc::now();
        let event = TrafficEvent {
            event_type: TRAFFIC_EVENT_SERVED.to_string(),
            occurred_at: Some(now_utc),
            received_at: Some(now_utc),
            tg_user_id: Some(uid),
            identity_source: IdentitySource::BotApi.as_str().to_string(),
            entry_kind: EntryKind::BotPrivate.as_str().to_string(),
            surface: "daily_digest".to_string(),
            bot_username: bot_username.to_string(),
            target_kind: "digest".to_string(),
            target_ref: digest.day.clone(),
            attribution_level: AttributionLevel::Exact.as_str().to_string(),
            ..TrafficEvent::default()
        }
        .with_dedupe(format!("digest_served:{uid}:{}", digest.day));
        let _ = storage.record_traffic_events(&[event]).await;
    }
    queued
}

/// 日报按钮 /start 回写：仅对带 daily_digest surface 的令牌生成精确 click 事件。
pub fn digest_click_event(
    token: &crate::traffic::TrafficToken,
    actor: &ActorContext,
    trace: &TrafficRef,
    placement: &str,
) -> Option<TrafficEvent> {
    if token.meta.get("surface").and_then(|v| v.as_str()) != Some("daily_digest") {
        return None;
    }
    Some(
        TrafficEvent::new(TRAFFIC_EVENT_CLICK, actor, trace)
            .with_attribution(AttributionLevel::Exact)
            .with_surface("daily_digest")
            .with_target(
                &token.target_kind,
                token.target_ref.clone(),
                token.target_url.clone(),
            )
            .with_placed(placement, None),
    )
}

/// 为单个订阅用户入队日报（幂等：dedupe_key = digest:<uid>:<day>）。
/// 返回 true 表示已入队；无订阅或入队失败返回 false。
pub async fn enqueue_daily_digest(
    storage: &dyn StorageRepository,
    bot_username: &str,
    uid: i64,
    now: DateTime<Utc>,
) -> bool {
    let bot_id = resolve_digest_bot_id(storage, bot_username).await;
    enqueue_daily_digest_for(storage, bot_username, bot_id, uid, now).await
}

/// 每日定时入口（由 server 的周期任务在每天固定时间调用）：给所有订阅用户入队日报。
/// 返回 (入队数, 订阅数)。
pub async fn enqueue_daily_digests_now(
    storage: &dyn StorageRepository,
    bot_username: &str,
    now: DateTime<Utc>,
) -> (usize, usize) {
    let subscribers = storage.list_digest_subscribers().await.unwrap_or_default();
    let bot_id = resolve_digest_bot_id(storage, bot_username).await;
    let mut queued = 0usize;
    for uid in &subscribers {
        if enqueue_daily_digest_for(storage, bot_username, bot_id, *uid, now).await {
            queued += 1;
        }
    }
    (queued, subscribers.len())
}

/// 是否到了发送日报的时间（北京时间 09:00 之后且当天尚未发送过）。
pub fn digest_send_window_open(now: DateTime<Utc>) -> bool {
    let local = now.with_timezone(&crate::earning::beijing_tz());
    local.hour() >= 9
}

pub fn digest_day_label(now: DateTime<Utc>) -> String {
    let local = now.with_timezone(&crate::earning::beijing_tz());
    format!("{:04}-{:02}-{:02}", local.year(), local.month(), local.day())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_notify_vars_fill_all_template_variables() {
        let digest = DailyDigest {
            uid: 1,
            day: "2026-12-21".into(),
            hot_keywords: vec!["a".into(), "b".into()],
            new_ranked: vec!["新频道".into()],
            recommended: vec![],
            recommended_items: vec![],
            report: ProductPipelineReport::default(),
        };
        let vars = digest_notify_vars(&digest);
        assert_eq!(vars["日期"], "2026-12-21");
        assert_eq!(vars["热词"], "1. a\n2. b");
        assert_eq!(vars["新上榜"], "1. 新频道");
        assert_eq!(vars["推荐"], "—");
    }

    #[test]
    fn digest_click_event_requires_digest_surface_and_keeps_exact_target() {
        let mut token = crate::traffic::TrafficToken::new(
            TrafficPurpose::SearchIntent,
            1,
            1,
            "sousou_bot",
            EntryKind::DeepLink,
        );
        token.target_kind = "digest_keyword".into();
        token.target_ref = "rust 搜索".into();
        token.target_url = "rust 搜索".into();
        token.meta = serde_json::json!({"surface": "daily_digest"});
        let actor = ActorContext {
            tg_user_id: Some(1),
            identity_source: IdentitySource::TelegramMessage,
            bot_id: 1,
            bot_username: "sousou_bot".to_string(),
            chat_id: None,
            chat_type: ChatKind::Private,
            entry_kind: EntryKind::DeepLink,
            display_name: "tester".to_string(),
        };
        let trace = TrafficRef {
            traffic_token: Some(token.token.clone()),
            ..Default::default()
        };
        let event = digest_click_event(&token, &actor, &trace, "digest_hot").expect("digest click");
        assert_eq!(event.event_type, TRAFFIC_EVENT_CLICK);
        assert_eq!(event.surface, "daily_digest");
        assert_eq!(event.target_kind, "digest_keyword");
        assert_eq!(event.target_ref, "rust 搜索");
        assert_eq!(event.placement, "digest_hot");
        assert_eq!(event.attribution_level, "exact");

        token.meta = serde_json::json!({});
        assert!(digest_click_event(&token, &actor, &trace, "digest_hot").is_none());
    }

    #[test]
    fn send_window_is_beijing_nine() {
        // 2026-12-21 00:30 UTC = 08:30 北京 → 未到窗口
        let t = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 21, 0, 30, 0).unwrap();
        assert!(!digest_send_window_open(t));
        // 01:30 UTC = 09:30 北京 → 窗口开启
        let t2 = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 21, 1, 30, 0).unwrap();
        assert!(digest_send_window_open(t2));
        assert_eq!(digest_day_label(t2), "2026-12-21");
    }
}
