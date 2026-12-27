//! 榜单算法权重与打分纯函数：权重 JSON 装载/校验、`sousou_algo` 权重翻译、兜底打分。
//!
//! 从 `console::rankings` 抽出的「打分」一半（落库/CRUD 仍在 `rankings.rs`）：
//! 这里只做参数解析与纯计算，不写库、不碰 HTTP，便于单独测试与复用。

use chrono::Utc;
use serde_json::{json, Value};
use sousou_algo::rankings as rank_algo;
use sousou_core::*;
use crate::AdminState;

/// 权重在 `settings` 表里的 key（`admin_set_algorithm_weights` 写、读取侧统一合并默认值）。
pub(super) const RANKING_WEIGHTS_KEY: &str = "ranking_weights";

/// 把 `ranking_weights` JSON 翻译成 `sousou_algo::rankings` 的强类型权重。
/// 缺键/非法值一律回落默认值（与 `default_algorithm_weights` 同口径）。
pub(super) fn ranking_weights_from_value(v: &Value) -> rank_algo::BoardWeights {
    let channel = v.get("channel").cloned().unwrap_or(Value::Null);
    let group = v.get("group").cloned().unwrap_or(Value::Null);
    let video = v.get("video").cloned().unwrap_or(Value::Null);
    let newcomer = v.get("newcomer").cloned().unwrap_or(Value::Null);
    rank_algo::BoardWeights {
        channel: rank_algo::ChannelBoardWeights {
            quality: weight(&channel, "quality", 0.60),
            freshness: weight(&channel, "freshness", 0.40),
            tgcred_share: weight(&channel, "tgcred_share", 0.20),
            freshness_half_life_hours: weight(&channel, "freshness_half_life_hours", 72.0),
        },
        group: rank_algo::GroupBoardWeights {
            online: weight(&group, "online", 0.50),
            activity: weight(&group, "activity", 0.35),
            freshness: weight(&group, "freshness", 0.15),
            freshness_half_life_hours: weight(&group, "freshness_half_life_hours", 168.0),
        },
        video: rank_algo::VideoBoardWeights {
            quality: weight(&video, "quality", 0.60),
            engagement: weight(&video, "engagement", 0.40),
        },
        newcomer: rank_algo::NewcomerBoardWeights {
            recency: weight(&newcomer, "recency", 0.40),
            quality: weight(&newcomer, "quality", 0.60),
            tgcred_share: weight(&newcomer, "tgcred_share", 0.30),
            window_days: weight(&newcomer, "window_days", 30.0),
        },
        thresholds: rank_algo::BoardThresholds {
            group_min_members: threshold(v, "group_min_members", 50),
            channel_min_members: threshold(v, "channel_min_members", 100),
            newcomer_min_members: threshold(v, "newcomer_min_members", 50),
        },
    }
}

fn default_algorithm_weights() -> Value {
    json!({
        "version": 1,
        "channel": { "quality": 0.60, "freshness": 0.40, "tgcred_share": 0.20, "freshness_half_life_hours": 72.0 },
        "group": { "online": 0.50, "activity": 0.35, "freshness": 0.15, "freshness_half_life_hours": 168.0 },
        "video": { "quality": 0.60, "engagement": 0.40 },
        "newcomer": { "recency": 0.40, "quality": 0.60, "tgcred_share": 0.30, "window_days": 30.0 },
        "thresholds": {
            "group_min_members": 50,
            "channel_min_members": 100,
            "newcomer_min_members": 50
        }
    })
}

fn deep_merge(base: &mut Value, over: &Value) {
    match (base, over) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, v) in b {
                deep_merge(a.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (slot, v) => *slot = v.clone(),
    }
}

/// 读 `ranking_weights` 并深合并到默认值上（存量库缺字段时仍拿到完整权重）。
pub(super) async fn load_algorithm_weights(st: &AdminState) -> Value {
    let mut out = default_algorithm_weights();
    if let Ok(Some(stored)) = st.engine.storage.get_setting(RANKING_WEIGHTS_KEY).await {
        deep_merge(&mut out, &stored);
    }
    out
}

fn weight(section: &Value, key: &str, fallback: f64) -> f64 {
    section
        .get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(fallback)
}

fn threshold(weights: &Value, key: &str, fallback: i32) -> i32 {
    weights
        .get("thresholds")
        .and_then(|v| v.get(key))
        .and_then(Value::as_i64)
        .unwrap_or(fallback as i64) as i32
}

pub(super) fn clamp01(v: f64) -> f64 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

fn freshness_hours(peer: Option<&TgPeer>, fallback_hours: f64) -> f64 {
    let Some(peer) = peer else { return 1.0 };
    let at = peer.last_message_at.unwrap_or(peer.updated_at);
    let hours = (Utc::now() - at).num_minutes().max(0) as f64 / 60.0;
    let half_life = fallback_hours.max(1.0);
    (-std::f64::consts::LN_2 * hours / half_life).exp()
}

fn peer_rating(peer: Option<&TgPeer>, members: i32, tgcred_share: f64) -> (f64, f64) {
    let members = members.max(1) as f64;
    let audience = ((members + 1.0).log10() - 2.0).clamp(0.0, 1.0) / 4.0;
    let quality = peer.map(|p| clamp01(p.quality_score)).unwrap_or(audience.max(0.35));
    let cred = peer.map(|p| clamp01(p.tgcred_score)).unwrap_or(0.5);
    let rating = clamp01((1.0 - tgcred_share) * quality + tgcred_share * cred);
    (quality, rating)
}

/// 后台列表里「没有 `sousou_algo::evaluate_*` 可用」时的兜底打分（例如视频人工条目）。
pub(super) fn score_for_submission(
    kind: &str,
    peer: Option<&TgPeer>,
    members: i32,
    weights: &Value,
) -> f64 {
    let channel = weights.get("channel").cloned().unwrap_or(Value::Null);
    let group = weights.get("group").cloned().unwrap_or(Value::Null);
    let newcomer = weights.get("newcomer").cloned().unwrap_or(Value::Null);
    match kind {
        "channel" => {
            let (_, rating) = peer_rating(peer, members, weight(&channel, "tgcred_share", 0.2));
            let fresh = freshness_hours(peer, weight(&channel, "freshness_half_life_hours", 72.0));
            clamp01(weight(&channel, "quality", 0.6) * rating + weight(&channel, "freshness", 0.4) * fresh)
        }
        "group" => {
            let members_n = members.max(1) as f64;
            let online_ratio = peer
                .map(|p| p.online_count.max(0) as f64 / members_n)
                .unwrap_or(0.0)
                .max(1e-4);
            let online = ((online_ratio.log10() + 2.5) / 1.5).clamp(0.0, 1.0);
            let active = peer.map(|p| clamp01(p.active_posters_ratio)).unwrap_or(0.5);
            let activity = (0.6 * active + 0.4 * 0.5).clamp(0.0, 1.0);
            let fresh = freshness_hours(peer, weight(&group, "freshness_half_life_hours", 168.0));
            clamp01(
                weight(&group, "online", 0.5) * online
                    + weight(&group, "activity", 0.35) * activity
                    + weight(&group, "freshness", 0.15) * fresh,
            )
        }
        "video" => {
            let (quality, _) = peer_rating(peer, members, 0.2);
            let video = weights.get("video").cloned().unwrap_or(Value::Null);
            clamp01(weight(&video, "quality", 0.6) * quality + weight(&video, "engagement", 0.4) * 0.5)
        }
        _ => {
            let (_, rating) = peer_rating(peer, members, weight(&newcomer, "tgcred_share", 0.3));
            let recency = 1.0;
            clamp01(weight(&newcomer, "recency", 0.4) * recency + weight(&newcomer, "quality", 0.6) * rating)
        }
    }
}

/// 权重落库前的校验：每个榜的权重项必须是 0..1 的数且和为 1.0（容差 0.05）。
pub(super) fn validate_algorithm_weights(v: &Value) -> std::result::Result<(), String> {
    if !v.is_object() {
        return Err("weights must be a JSON object".to_string());
    }
    for (section, keys) in [
        ("channel", &["quality", "freshness"][..]),
        ("group", &["online", "activity", "freshness"][..]),
        ("video", &["quality", "engagement"][..]),
        ("newcomer", &["recency", "quality"][..]),
    ] {
        let obj = v
            .get(section)
            .and_then(Value::as_object)
            .ok_or_else(|| format!("missing section: {section}"))?;
        let mut sum = 0.0;
        for key in keys {
            let n = obj
                .get(*key)
                .and_then(Value::as_f64)
                .ok_or_else(|| format!("{section}.{key} must be a number"))?;
            if !(0.0..=1.0).contains(&n) {
                return Err(format!("{section}.{key} must be within 0..1"));
            }
            sum += n;
        }
        if (sum - 1.0).abs() > 0.051 {
            return Err(format!("{section} weights must sum to 1.0 (got {sum:.2})"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod admission_weight_tests {
    use super::*;

    #[test]
    fn default_weights_are_valid_and_normalized() {
        let weights = default_algorithm_weights();
        validate_algorithm_weights(&weights).unwrap();
        assert!((weight(&weights["channel"], "quality", 0.0) + weight(&weights["channel"], "freshness", 0.0) - 1.0).abs() < 0.01);
    }

    #[test]
    fn invalid_weight_sum_is_rejected() {
        let mut weights = default_algorithm_weights();
        weights["channel"]["quality"] = json!(0.9);
        assert!(validate_algorithm_weights(&weights).is_err());
    }
}
