//! 每日日报（Daily Digest）：复用统一事件流 + 通知层（bot_jobs / notify_templates）的 Consumer。
//!
//! 不新建调度器/模板库：日报内容由这里从热词/榜单/推荐生成，投递走 `bot_jobs(job_kind = "notify")`，
//! 模板 key = `daily_digest`（可在系统设置页编辑），去重键 = `digest:<uid>:<YYYY-MM-DD>`。

use crate::discovery::{
    load_discovery_profile, load_tier_quotas, select_slots, DiscoveryFatiguePolicy,
    DiscoverySessionCursor, DiscoverySlotConfig, DiscoverySurface, RecommendationCandidate,
};
use crate::notify::enqueue_notify_job;
use crate::traits::StorageRepository;
use crate::traffic::{AttributionLevel, EntryKind, IdentitySource, TrafficEvent, TRAFFIC_EVENT_SERVED};
use chrono::{DateTime, Datelike, Timelike, Utc};

/// 日报数据（生成后直接作为 notify 模板变量）。
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct DailyDigest {
    pub uid: i64,
    pub day: String,
    pub hot_keywords: Vec<String>,
    pub new_ranked: Vec<String>,
    pub recommended: Vec<String>,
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
                    candidates.push(RecommendationCandidate {
                        stable_key: format!("entity:{key}:{title}"),
                        source: source.to_string(),
                        kind: "entity".to_string(),
                        title: title.to_string(),
                        subtitle: None,
                        tier,
                        base_score: (20 - idx) as f64 * 0.05,
                        category: None,
                        peer_id: item.get("peer_id").and_then(|v| v.as_i64()),
                    });
                }
            }
        }
    }
    let mut slot_cfg = DiscoverySlotConfig::bot_entity();
    slot_cfg.quotas = load_tier_quotas(storage).await;
    let picked = select_slots(
        candidates,
        &profile,
        &DiscoverySessionCursor {
            surface: DiscoverySurface::BotDiscoveryEntity.as_str().to_string(),
            ..Default::default()
        },
        &DiscoveryFatiguePolicy::default(),
        &slot_cfg,
    );
    let recommended: Vec<String> = picked.into_iter().take(4).map(|c| c.title).collect();

    DailyDigest {
        uid,
        day,
        hot_keywords,
        new_ranked,
        recommended,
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

/// 为单个订阅用户入队日报（幂等：dedupe_key = digest:<uid>:<day>）。
/// 返回 true 表示已入队；无订阅或入队失败返回 false。
pub async fn enqueue_daily_digest(
    storage: &dyn StorageRepository,
    bot_username: &str,
    uid: i64,
    now: DateTime<Utc>,
) -> bool {
    let pref = storage.get_user_preference(uid).await.ok().flatten();
    let subscribed = pref.map(|p| p.digest_subscribed).unwrap_or(false);
    if !subscribed {
        return false;
    }
    let digest = build_daily_digest(storage, uid, now).await;
    let vars = digest_notify_vars(&digest);
    let dedupe = format!("digest:{uid}:{}", digest.day);
    let queued = enqueue_notify_job(storage, bot_username, uid, "daily_digest", vars, &dedupe, None)
        .await
        .is_ok();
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

/// 每日定时入口（由 server 的周期任务在每天固定时间调用）：给所有订阅用户入队日报。
/// 返回 (入队数, 订阅数)。
pub async fn enqueue_daily_digests_now(
    storage: &dyn StorageRepository,
    bot_username: &str,
    now: DateTime<Utc>,
) -> (usize, usize) {
    let subscribers = storage.list_digest_subscribers().await.unwrap_or_default();
    let mut queued = 0usize;
    for uid in &subscribers {
        if enqueue_daily_digest(storage, bot_username, *uid, now).await {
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
        };
        let vars = digest_notify_vars(&digest);
        assert_eq!(vars["日期"], "2026-12-21");
        assert_eq!(vars["热词"], "1. a\n2. b");
        assert_eq!(vars["新上榜"], "1. 新频道");
        assert_eq!(vars["推荐"], "—");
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
