//! 四榜评分算法（频道 / 群组 / 视频 / 新秀）。
//!
//! 全部是纯函数：输入 `tg_peers`、`content_stats`、视频文档与首次收录时间，
//! 输出 0..1 综合分与是否达标。权重与准入门槛来自后台 `app_settings.ranking_weights`
//! （`BoardWeights::default()` 与迁移 0021 的种子一致）。
//!
//! 排序契约（四榜统一）：`pinned` → 人工 `sort`（>0）→ 算法 `score` 降序。
//! 落盘与定时重算见 `sousou-admin::console::recompute_rankings`。

use crate::quality::content_quality;
use crate::video_vertical::evaluate_video_quality;
use chrono::{DateTime, Utc};
use sousou_core::{ContentStats, DocKind, IndexedDocument, TgPeer};

/// 评级 E 档下限；低于它视为未达标（后台显示 `-`）。
pub const GRADE_E_MIN: f64 = 0.20;

pub fn clamp01(v: f64) -> f64 {
    if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 }
}

// 评级判定/层级的唯一实现是 `sousou_core::TgPeer::{is_collected_tier, search_tier_rank}`；
// 本文件不再自带 tier 字符串的同义实现（调用点统一走 `peer.is_collected_tier()`）。

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelBoardWeights {
    pub quality: f64,
    pub freshness: f64,
    pub tgcred_share: f64,
    pub freshness_half_life_hours: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroupBoardWeights {
    pub online: f64,
    pub activity: f64,
    pub freshness: f64,
    pub freshness_half_life_hours: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VideoBoardWeights {
    pub quality: f64,
    pub engagement: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NewcomerBoardWeights {
    pub recency: f64,
    pub quality: f64,
    pub tgcred_share: f64,
    pub window_days: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardThresholds {
    pub group_min_members: i32,
    pub channel_min_members: i32,
    pub newcomer_min_members: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardWeights {
    pub channel: ChannelBoardWeights,
    pub group: GroupBoardWeights,
    pub video: VideoBoardWeights,
    pub newcomer: NewcomerBoardWeights,
    pub thresholds: BoardThresholds,
}

impl Default for BoardWeights {
    fn default() -> Self {
        Self {
            channel: ChannelBoardWeights {
                quality: 0.60,
                freshness: 0.40,
                tgcred_share: 0.20,
                freshness_half_life_hours: 72.0,
            },
            group: GroupBoardWeights {
                online: 0.50,
                activity: 0.35,
                freshness: 0.15,
                freshness_half_life_hours: 168.0,
            },
            video: VideoBoardWeights {
                quality: 0.60,
                engagement: 0.40,
            },
            newcomer: NewcomerBoardWeights {
                recency: 0.40,
                quality: 0.60,
                tgcred_share: 0.30,
                window_days: 30.0,
            },
            thresholds: BoardThresholds {
                group_min_members: 50,
                channel_min_members: 100,
                newcomer_min_members: 50,
            },
        }
    }
}

/// 单个对象在某个榜单上的评估结果。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoardEval {
    /// 0..1 综合分。
    pub score: f64,
    /// 是否通过该榜硬门槛（未达标不上榜）。
    pub qualified: bool,
}


/// 更新/活跃新鲜度：半衰期指数衰减，0..1。
fn freshness(now: DateTime<Utc>, last: Option<DateTime<Utc>>, half_life_hours: f64) -> f64 {
    let Some(last) = last else { return 0.0 };
    let hours = (now - last).num_minutes().max(0) as f64 / 60.0;
    let half_life = if half_life_hours.is_finite() && half_life_hours > 0.0 {
        half_life_hours
    } else {
        72.0
    };
    (-std::f64::consts::LN_2 * hours / half_life).exp()
}

/// 频道榜：更新 + 质量。
///
/// `Q = (1 - tgcred_share) * content_quality + tgcred_share * tgcred`
/// `U = exp(-ln2 * idle_hours / half_life)`
/// `score = quality_weight * Q + freshness_weight * U`
///
/// 门槛：频道、active、非高仿、成员数达到频道门槛、内容质量 ≥ E 档、综合分 ≥ E 档。
pub fn evaluate_channel(
    peer: &TgPeer,
    stats: Option<&ContentStats>,
    now: DateTime<Utc>,
    w: &BoardWeights,
) -> BoardEval {
    let q_raw = clamp01(content_quality(peer, stats, now));
    let share = clamp01(w.channel.tgcred_share);
    let q = clamp01((1.0 - share) * q_raw + share * clamp01(peer.tgcred_score));
    let last = stats
        .and_then(|s| s.last_post)
        .or(peer.last_message_at)
        .unwrap_or(peer.updated_at);
    let fresh = freshness(now, Some(last), w.channel.freshness_half_life_hours);
    let score = clamp01(w.channel.quality * q + w.channel.freshness * fresh);
    let qualified = peer.peer_type == "channel"
        && peer.is_indexed()
        && peer.is_collected_tier()
        && !peer.impersonation_risk
        && peer.member_count >= w.thresholds.channel_min_members
        && q_raw >= GRADE_E_MIN
        && score >= GRADE_E_MIN;
    BoardEval { score, qualified }
}

/// 群组榜：活跃 + 在线。
///
/// `O = clamp((log10(max(online_ratio, 1e-4)) + 2.5) / 1.5)`
/// `P = clamp((log10(max(active_posters_ratio, 1e-4)) + 2.0) / 1.5)`
/// `M = clamp(daily_posts / members / 0.05)`
/// `A = 0.6 * P + 0.4 * M`
/// `score = online_w * O + activity_w * A + freshness_w * freshness`
///
/// 门槛：group/forum、active、非高仿、成员数达到群组门槛、非僵尸群（大群但几乎无人在线/发言）、综合分 ≥ E 档。
pub fn evaluate_group(
    peer: &TgPeer,
    stats: Option<&ContentStats>,
    daily_posts: Option<f64>,
    now: DateTime<Utc>,
    w: &BoardWeights,
) -> BoardEval {
    let members = peer.member_count.max(1) as f64;
    let raw_online_ratio = peer.online_count.max(0) as f64 / members;
    let online = ((raw_online_ratio.max(1e-4).log10() + 2.5) / 1.5).clamp(0.0, 1.0);
    let posters = clamp01(peer.active_posters_ratio);
    let posters_norm = ((posters.max(1e-4).log10() + 2.0) / 1.5).clamp(0.0, 1.0);
    let msg_ratio = clamp01(daily_posts.unwrap_or(0.0).max(0.0) / members / 0.05);
    let activity = clamp01(0.6 * posters_norm + 0.4 * msg_ratio);
    let last = stats
        .and_then(|s| s.last_post)
        .or(peer.last_message_at)
        .unwrap_or(peer.updated_at);
    let fresh = freshness(now, Some(last), w.group.freshness_half_life_hours);
    let score = clamp01(w.group.online * online + w.group.activity * activity + w.group.freshness * fresh);
    let zombie = peer.member_count >= 5000 && raw_online_ratio < 0.003 && posters < 0.002;
    let qualified = matches!(peer.peer_type.as_str(), "group" | "forum")
        && peer.is_indexed()
        && peer.is_collected_tier()
        && !peer.impersonation_risk
        && peer.member_count >= w.thresholds.group_min_members
        && !zombie
        && score >= GRADE_E_MIN;
    BoardEval { score, qualified }
}

/// 视频榜：内容质量 + 互动。
///
/// `V = evaluate_video_quality(...)`（长片 / 高清 / 直链 / 中字加分）
/// `E = clamp((ln(views+1)/12 + ln(forwards+1)/10 + ln(clicks+1)/8) / 3)`
/// `score = quality_w * V + engagement_w * E`（短预告 ×0.7）
///
/// 门槛：video、非诱饵短片、来源频道/群组 active 且非高仿、来源内容质量 ≥ E 档、综合分 ≥ E 档。
pub fn evaluate_video(
    doc: &IndexedDocument,
    source_peer: Option<&TgPeer>,
    source_quality: Option<f64>,
    w: &BoardWeights,
) -> BoardEval {
    if doc.doc_kind != DocKind::Video {
        return BoardEval { score: 0.0, qualified: false };
    }
    let vq = evaluate_video_quality(doc.doc_kind, &doc.title, &doc.body, &doc.media_meta);
    let views = doc.views.max(0) as f64;
    let forwards = doc.forwards.max(0) as f64;
    let clicks = doc.clicks as f64;
    let engagement = clamp01(
        (((views + 1.0).ln() / 12.0)
            + ((forwards + 1.0).ln() / 10.0)
            + ((clicks + 1.0).ln() / 8.0))
            / 3.0,
    );
    let mut score = clamp01(w.video.quality * clamp01(vq.quality_score) + w.video.engagement * engagement);
    if vq.is_short_preview {
        // 90 秒以下预告降权 30%，不直接剔除。
        score = clamp01(score * 0.7);
    }
    let source_ok = source_peer.is_some_and(|p| {
        p.is_indexed() && !p.impersonation_risk && p.is_collected_tier()
    }) && source_quality.is_some_and(|q| q >= GRADE_E_MIN);
    let qualified = !vq.is_bait_clip && source_ok && score >= GRADE_E_MIN;
    BoardEval { score, qualified }
}

/// 新秀榜：收录时间窗 + 评级。
///
/// `T = clamp(1 - age_days / window_days)`
/// `R = (1 - tgcred_share) * content_quality + tgcred_share * tgcred`
/// `score = recency_w * T + quality_w * R`
///
/// 门槛：有首次收录时间且在窗口内、频道/群组/forum、active、非高仿、成员数达标、内容质量与综合分 ≥ E 档。
pub fn evaluate_newcomer(
    peer: &TgPeer,
    stats: Option<&ContentStats>,
    now: DateTime<Utc>,
    w: &BoardWeights,
) -> BoardEval {
    let q_raw = clamp01(content_quality(peer, stats, now));
    let share = clamp01(w.newcomer.tgcred_share);
    let rating = clamp01((1.0 - share) * q_raw + share * clamp01(peer.tgcred_score));
    let window = if w.newcomer.window_days.is_finite() && w.newcomer.window_days > 0.0 {
        w.newcomer.window_days
    } else {
        30.0
    };
    // 新秀榜只收 F 档（全量收录·新秀期）；30 天窗口从进入 F 档的 tier_since 起算。
    let is_f = peer.tier.eq_ignore_ascii_case("F");
    let age_days = peer.tier_since.map(|t| (now - t).num_minutes().max(0) as f64 / 1440.0);
    let recency = if is_f {
        age_days.map(|d| clamp01(1.0 - d / window)).unwrap_or(0.0)
    } else {
        0.0
    };
    let score = clamp01(w.newcomer.recency * recency + w.newcomer.quality * rating);
    let in_window = is_f && age_days.is_some_and(|d| d <= window);
    let qualified = in_window
        && matches!(peer.peer_type.as_str(), "channel" | "group" | "forum")
        && peer.is_indexed()
        && peer.is_collected_tier()
        && !peer.impersonation_risk
        && peer.member_count >= w.thresholds.newcomer_min_members
        && q_raw >= GRADE_E_MIN
        && score >= GRADE_E_MIN;
    BoardEval { score, qualified }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn peer(kind: &str, members: i32, online: i32, avg_views: f64, quality: f64, cred: f64) -> TgPeer {
        TgPeer {
            id: 1,
            username: Some("demo".into()),
            invite_hash: None,
            peer_type: kind.into(),
            title: "Demo".into(),
            about: String::new(),
            member_count: members,
            online_count: online,
            avg_views,
            active_posters_ratio: 0.1,
            tgcred_score: cred,
            quality_score: quality,
            impersonation_risk: false,
            is_nsfw: false,
            simhash: 0,
            status: sousou_core::PEER_STATUS_INDEXED.into(),
            tier: "E".to_string(),
            tier_since: Some(chrono::Utc::now()),
            resident_account_id: None,
            last_crawled_msg_id: 0,
            last_message_at: Some(Utc::now()),
            updated_at: Utc::now(),
        }
    }

    fn stats(posts: usize, substantive: usize, days_old: i64, views: f64) -> ContentStats {
        ContentStats {
            posts,
            substantive,
            last_post: Some(Utc::now() - Duration::days(days_old)),
            avg_post_views: views,
            mature_posts: posts,
            mature_avg_views: views,
            ..Default::default()
        }
    }

    fn video(duration: u32, direct: bool, views: i32, forwards: i32, clicks: u64) -> IndexedDocument {
        IndexedDocument {
            doc_id: "msg:1:1".into(),
            doc_kind: DocKind::Video,
            peer_id: 1,
            peer_username: Some("demo".into()),
            peer_title: "Demo".into(),
            message_id: Some(1),
            url: "https://t.me/demo/1".into(),
            title: "完整长片 高清 中文字幕".into(),
            body: "正片直出".into(),
            media_codes: vec![],
            media_meta: sousou_core::MediaMeta {
                duration_secs: Some(duration),
                file_size_bytes: Some(900 * 1024 * 1024),
                width: Some(1920),
                height: Some(1080),
                has_chinese_sub: true,
                has_direct_media: direct,
                ..Default::default()
            },
            media_fingerprint: 0,
            is_nsfw: false,
            has_vector: false,
            tier: String::new(),
            gate_reason: String::new(),
            status: sousou_core::PEER_STATUS_INDEXED.to_string(),
            views,
            forwards,
            replies: 0,
            reactions: 0,            impressions: 0,
            clicks,
            simhash: 0,
            published_at: Utc::now() - Duration::hours(2),
            indexed_at: Utc::now(),
        }
    }

    #[test]
    fn collected_tiers_and_priority_ladder() {
        let with_tier = |tier: &str| {
            let mut p = peer("channel", 0, 0, 0.0, 0.0, 0.0);
            p.tier = tier.to_string();
            p
        };
        assert!(with_tier("D").is_collected_tier() && with_tier("E").is_collected_tier());
        assert!(with_tier("F").is_collected_tier() && with_tier("G").is_collected_tier());
        assert!(!with_tier("").is_collected_tier());
        assert!(with_tier("D").search_tier_rank() > with_tier("E").search_tier_rank());
        assert!(with_tier("E").search_tier_rank() > with_tier("F").search_tier_rank());
        assert!(with_tier("F").search_tier_rank() > with_tier("G").search_tier_rank());
    }

    #[test]
    fn channel_board_ranks_quality_and_recent_updates_and_gates_bad_peers() {
        let w = BoardWeights::default();
        let now = Utc::now();
        let fresh = peer("channel", 20_000, 0, 4_000.0, 0.8, 0.8);
        let stale = peer("channel", 20_000, 0, 4_000.0, 0.8, 0.8);
        let a = evaluate_channel(&fresh, Some(&stats(60, 55, 0, 4_000.0)), now, &w);
        let b = evaluate_channel(&stale, Some(&stats(60, 55, 30, 4_000.0)), now, &w);
        assert!(a.qualified && b.qualified, "{a:?} {b:?}");
        assert!(a.score > b.score, "{} <= {}", a.score, b.score);

        let mut impersonator = fresh.clone();
        impersonator.impersonation_risk = true;
        assert!(!evaluate_channel(&impersonator, Some(&stats(60, 55, 0, 4_000.0)), now, &w).qualified);

        let small = peer("channel", 50, 0, 4_000.0, 0.8, 0.8);
        assert!(!evaluate_channel(&small, Some(&stats(60, 55, 0, 4_000.0)), now, &w).qualified);

        let bought = peer("channel", 54_000, 0, 200.0, 0.5, 0.9);
        assert!(!evaluate_channel(&bought, Some(&stats(80, 70, 2, 200.0)), now, &w).qualified);

        // 空评级（未收录）不得进入频道榜；G/F/E/D 都可进入榜单。
        for tier in [""] {
            let mut unclaimed = fresh.clone();
            unclaimed.tier = tier.into();
            assert!(!evaluate_channel(&unclaimed, Some(&stats(60, 55, 0, 4_000.0)), now, &w).qualified);
        }
    }

    #[test]
    fn group_board_rewards_online_and_activity_and_rejects_zombies() {
        let w = BoardWeights::default();
        let now = Utc::now();
        let alive = peer("group", 10_000, 800, 0.0, 0.6, 0.7);
        let dead = peer("group", 10_000, 0, 0.0, 0.6, 0.7);
        let a = evaluate_group(&alive, Some(&stats(20, 18, 0, 100.0)), Some(400.0), now, &w);
        let b = evaluate_group(&dead, Some(&stats(20, 18, 40, 100.0)), Some(0.0), now, &w);
        assert!(a.qualified, "{a:?}");
        assert!(!b.qualified, "inactive large group must fail: {b:?}");
        assert!(a.score > b.score);

        let mut zombie = peer("group", 20_000, 10, 0.0, 0.6, 0.7);
        zombie.active_posters_ratio = 0.0;
        let e = evaluate_group(&zombie, Some(&stats(5, 4, 1, 10.0)), Some(0.0), now, &w);
        assert!(!e.qualified, "zombie must fail: {e:?}");
    }

    #[test]
    fn video_board_uses_quality_and_engagement_and_filters_bait_short() {
        let w = BoardWeights::default();
        let source = peer("channel", 50_000, 0, 5_000.0, 0.8, 0.8);
        let good = video(2400, true, 12_000, 300, 80);
        let weak = video(300, false, 40, 0, 0);
        let good_ev = evaluate_video(&good, Some(&source), Some(0.7), &w);
        let weak_ev = evaluate_video(&weak, Some(&source), Some(0.7), &w);
        assert!(good_ev.qualified, "{good_ev:?}");
        assert!(good_ev.score > weak_ev.score);
        let mut flat = video(30, false, 0, 0, 0);
        flat.title = "片段".into();
        flat.body = String::new();
        flat.media_meta.file_size_bytes = None;
        flat.media_meta.width = None;
        flat.media_meta.height = None;
        flat.media_meta.has_chinese_sub = false;
        let flat_ev = evaluate_video(&flat, Some(&source), Some(0.7), &w);
        assert!(flat_ev.score < GRADE_E_MIN && !flat_ev.qualified, "{flat_ev:?}");

        let mut bait = video(38, true, 15_000, 5, 12);
        bait.title = "🔥 超火热门神作中文字幕 完整版".into();
        bait.body = "精彩38秒抢先看！看完整版进门槛群解锁全集".into();
        let bait_ev = evaluate_video(&bait, Some(&source), Some(0.7), &w);
        assert!(!bait_ev.qualified, "bait clip must be excluded: {bait_ev:?}");

        let mut preview = video(60, true, 2_000, 20, 4);
        preview.body = "正片预览".into();
        let full = video(2400, true, 2_000, 20, 4);
        let p_ev = evaluate_video(&preview, Some(&source), Some(0.7), &w);
        let f_ev = evaluate_video(&full, Some(&source), Some(0.7), &w);
        assert!(p_ev.score < f_ev.score, "short preview should be discounted");
    }

    #[test]
    fn newcomer_board_uses_f_tier_window_and_rating() {
        let w = BoardWeights::default();
        let now = Utc::now();
        let st = stats(30, 26, 1, 3_000.0);
        let mut p = peer("channel", 2_000, 0, 3_000.0, 0.7, 0.7);
        p.tier = "F".into();
        p.tier_since = Some(now - Duration::days(1));
        let new_ev = evaluate_newcomer(&p, Some(&st), now, &w);
        p.tier_since = Some(now - Duration::days(20));
        let old_ev = evaluate_newcomer(&p, Some(&st), now, &w);
        p.tier_since = Some(now - Duration::days(45));
        let outside = evaluate_newcomer(&p, Some(&st), now, &w);
        p.tier_since = None;
        let unknown = evaluate_newcomer(&p, Some(&st), now, &w);
        assert!(new_ev.qualified && old_ev.qualified, "{new_ev:?} {old_ev:?}");
        assert!(new_ev.score > old_ev.score);
        assert!(!outside.qualified && !unknown.qualified);

        // D 已毕业、F/G 未收录：都不进新秀榜。
        for tier in ["D", "E", "G"] {
            p.tier = tier.into();
            p.tier_since = Some(now - Duration::days(1));
            assert!(!evaluate_newcomer(&p, Some(&st), now, &w).qualified, "{tier}");
        }
    }

    #[test]
    fn custom_weights_change_the_result() {
        let now = Utc::now();
        let p = peer("channel", 20_000, 0, 4_000.0, 0.8, 0.8);
        let st = stats(60, 55, 40, 4_000.0);
        let default = evaluate_channel(&p, Some(&st), now, &BoardWeights::default());
        let mut w = BoardWeights::default();
        w.channel.quality = 1.0;
        w.channel.freshness = 0.0;
        let quality_only = evaluate_channel(&p, Some(&st), now, &w);
        assert!(quality_only.score > default.score, "{} vs {}", quality_only.score, default.score);
    }
}
