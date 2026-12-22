//! 发现页统一推荐引擎（DiscoveryEngine）：
//! Providers（候选来源）→ Feature/Scoring → SlotPolicy（D4E3F2G1 + 动态补位）→ SessionCursor（换一批）。
//!
//! 第一版只接确定性规则，但结构是长期框架：
//! - Bot 发现页顶部实体推荐 = 频道/群组/内容（来自四榜快照 + 分类热词回退）；
//! - MiniApp 分类关键词个性化 = 分类热词按用户行为画像（分类亲和/关键词亲和/显式偏好）重排；
//! - 换一批只刷新顶部实体区：用持久化 session（round + seen_keys）做已看/疲劳，不使用纯 hash 重抽。

use crate::product_pipeline::{
    PipelineDegradation, ProductPipelineConfig, ProductPipelineReport, ProductSurface,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

/// 一个展示槽位/候选的分类标签（决定 D/E/F/G 分层权重）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntityTier {
    D,
    E,
    F,
    G,
    Unranked,
}

impl EntityTier {
    pub fn from_tier_str(tier: &str) -> Self {
        match tier.trim().to_ascii_uppercase().as_str() {
            "D" => Self::D,
            "E" => Self::E,
            "F" => Self::F,
            "G" => Self::G,
            _ => Self::Unranked,
        }
    }

    /// 槽位权重：D 最高（顶部），其次 E/F/G，未评级最低。
    pub fn slot_weight(self) -> f64 {
        match self {
            Self::D => 1.0,
            Self::E => 0.75,
            Self::F => 0.5,
            Self::G => 0.25,
            Self::Unranked => 0.1,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::D => "D",
            Self::E => "E",
            Self::F => "F",
            Self::G => "G",
            Self::Unranked => "",
        }
    }
}

/// 推荐候选（统一模型；不同 Provider 产出同一种候选）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecommendationCandidate {
    pub stable_key: String,
    pub source: String,
    /// entity | keyword
    pub kind: String,
    pub title: String,
    pub subtitle: Option<String>,
    #[serde(default)]
    pub tier: Option<EntityTier>,
    #[serde(default)]
    pub base_score: f64,
    /// 关联的分类（用于用户分类亲和加权 / 疲劳）
    #[serde(default)]
    pub category: Option<String>,
    /// 关联主体（频道/群组）或文档
    #[serde(default)]
    pub peer_id: Option<i64>,
}

/// 自然结果 D/E/F/G 分层配额默认值（D→G 顺序）：每页 10 个自然位时 4D/3E/2F/1G。
pub const DEFAULT_TIER_QUOTAS: [usize; 4] = [4, 3, 2, 1];
/// `app_settings` 键：搜索与发现页共用的 D/E/F/G 配额（JSON 数组，如 `[4,3,2,1]`）。
/// 缺失或非法时回退 `DEFAULT_TIER_QUOTAS`；后续系统设置页的变量编辑从这一处读写。
pub const TIER_QUOTAS_SETTING_KEY: &str = "tier_quotas_defg";

/// 解析 D/E/F/G 配额配置：必须是 4 个非负整数且总和大于 0。
pub fn parse_tier_quotas(value: &serde_json::Value) -> Option<[usize; 4]> {
    let arr = value.as_array()?;
    if arr.len() != 4 {
        return None;
    }
    let mut out = [0usize; 4];
    for (i, v) in arr.iter().enumerate() {
        out[i] = usize::try_from(v.as_u64()?).ok()?;
    }
    if out.iter().all(|q| *q == 0) {
        return None;
    }
    Some(out)
}

/// 读取共享配置的 D/E/F/G 配额；缺省或非法时回退默认值。
pub async fn load_tier_quotas(storage: &dyn crate::StorageRepository) -> [usize; 4] {
    match storage.get_setting(TIER_QUOTAS_SETTING_KEY).await {
        Ok(Some(value)) => parse_tier_quotas(&value).unwrap_or(DEFAULT_TIER_QUOTAS),
        _ => DEFAULT_TIER_QUOTAS,
    }
}

/// 用户画像（只读快照；显式偏好优先，行为推断衰减加权）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiscoveryUserProfile {
    #[serde(default)]
    pub explicit_domains: Vec<String>,
    #[serde(default)]
    pub explicit_content_types: Vec<String>,
    #[serde(default)]
    pub category_affinity: HashMap<String, f64>,
    #[serde(default)]
    pub keyword_affinity: Vec<(String, f64)>,
    #[serde(default)]
    pub adult_affinity: f64,
    /// 用户明确表达「不感兴趣」的主体/候选（反馈闭环，只用于发现页过滤，不参与搜索排序）。
    #[serde(default)]
    pub negative_peer_ids: Vec<i64>,
}

/// 会话游标（换一批：round + 已看 keys + 已见主体；持久化到 user_sessions）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiscoverySessionCursor {
    pub surface: String,
    pub round: usize,
    #[serde(default)]
    pub seen_keys: Vec<String>,
    #[serde(default)]
    pub seen_peers: Vec<i64>,
}

impl From<crate::user::UserBehaviorProfile> for DiscoveryUserProfile {
    fn from(p: crate::user::UserBehaviorProfile) -> Self {
        Self {
            explicit_domains: Vec::new(),
            explicit_content_types: Vec::new(),
            category_affinity: p.category_affinity,
            keyword_affinity: p.keyword_affinity,
            adult_affinity: p.adult_affinity,
            negative_peer_ids: Vec::new(),
        }
    }
}

impl DiscoveryUserProfile {
    /// 合并显式偏好（显式优先，行为推断衰减加权）与行为画像。
    pub fn merge_explicit(mut self, pref: &crate::user::UserPreference) -> Self {
        self.explicit_domains = pref.domains.clone();
        self.explicit_content_types = pref.content_types.clone();
        self
    }
}

/// 发现页打分：基础分 + 画像个性化（分类亲和/显式领域/内容类型）+ 已看疲劳。
pub fn score_candidate(
    candidate: &RecommendationCandidate,
    profile: &DiscoveryUserProfile,
    cursor: &DiscoverySessionCursor,
    config: &ProductPipelineConfig,
) -> f64 {
    let mut score = candidate.base_score.max(0.0);
    // 实体：评级分层权重；关键词：不套 D/E/F/G
    if let Some(tier) = candidate.tier {
        score += tier.slot_weight();
    }
    if let Some(cat) = &candidate.category {
        let affinity = profile.category_affinity.get(cat).copied().unwrap_or(0.0);
        score += affinity * 0.8;
        if profile.explicit_domains.iter().any(|d| d.eq_ignore_ascii_case(cat)) {
            score += 0.35;
        }
    }
    if candidate.kind == "keyword" {
        if let Some((_, kw_score)) = profile
            .keyword_affinity
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(&candidate.title))
        {
            score += kw_score * 0.6;
        }
    }
    if profile.explicit_content_types.iter().any(|t| t.eq_ignore_ascii_case(&candidate.kind)) {
        score += 0.15;
    }
    if cursor.seen_keys.iter().any(|k| k == &candidate.stable_key) {
        score *= config.seen_penalty;
    }
    if let Some(peer_id) = candidate.peer_id {
        if cursor.seen_peers.contains(&peer_id) {
            score *= config.seen_peer_penalty;
        }
    }
    score
}

/// 槽位策略：按 D/E/F/G 配额选满 page_size；某层不足时由其余层按分数动态补位。
/// 输出保持「分层优先」顺序：D → E → F → G → 补位，同层内按分数降序。
pub fn select_slots(
    candidates: Vec<RecommendationCandidate>,
    profile: &DiscoveryUserProfile,
    cursor: &DiscoverySessionCursor,
    config: &ProductPipelineConfig,
) -> Vec<RecommendationCandidate> {
    let page_size = config.page_size.max(1);
    let mut scored: Vec<(f64, RecommendationCandidate)> = candidates
        .into_iter()
        .map(|c| {
            let s = score_candidate(&c, profile, cursor, config);
            (s, c)
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.stable_key.cmp(&b.1.stable_key)));

    // 去重（stable_key）
    let mut deduped: Vec<(f64, RecommendationCandidate)> = Vec::new();
    let mut seen = HashSet::new();
    for (score, cand) in scored {
        if seen.insert(cand.stable_key.clone()) {
            deduped.push((score, cand));
        }
    }

    let blocked: HashSet<i64> = profile.negative_peer_ids.iter().copied().collect();
    let mut buckets: [Vec<(f64, RecommendationCandidate)>; 4] = Default::default();
    let mut rest: Vec<(f64, RecommendationCandidate)> = Vec::new();
    for (score, cand) in deduped {
        if cand.peer_id.is_some_and(|p| blocked.contains(&p)) {
            continue;
        }
        match cand.tier {
            Some(EntityTier::D) => buckets[0].push((score, cand)),
            Some(EntityTier::E) => buckets[1].push((score, cand)),
            Some(EntityTier::F) => buckets[2].push((score, cand)),
            Some(EntityTier::G) => buckets[3].push((score, cand)),
            _ => rest.push((score, cand)),
        }
    }
    let mut out: Vec<RecommendationCandidate> = Vec::new();
    for i in 0..4 {
        for _ in 0..config.tier_quotas[i] {
            if out.len() >= page_size {
                break;
            }
            if buckets[i].is_empty() {
                break;
            }
            out.push(buckets[i].remove(0).1);
        }
    }
    // 动态补位：剩余候选（各层余量 + 未评级）按分数补满
    let mut leftovers: Vec<(f64, RecommendationCandidate)> = Vec::new();
    for i in 0..4 {
        leftovers.extend(buckets[i].drain(..));
    }
    leftovers.extend(rest);
    leftovers.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.stable_key.cmp(&b.1.stable_key)));
    for (_, cand) in leftovers {
        if out.len() >= page_size {
            break;
        }
        out.push(cand);
    }
    out
}
pub fn next_cursor(
    surface: ProductSurface,
    current: &DiscoverySessionCursor,
    shown: &[RecommendationCandidate],
) -> DiscoverySessionCursor {
    let mut seen: Vec<String> = current.seen_keys.clone();
    let mut seen_peers: Vec<i64> = current.seen_peers.clone();
    for cand in shown {
        if !seen.contains(&cand.stable_key) {
            seen.push(cand.stable_key.clone());
        }
        if let Some(peer_id) = cand.peer_id {
            if !seen_peers.contains(&peer_id) {
                seen_peers.push(peer_id);
            }
        }
    }
    if seen.len() > 200 {
        let drain = seen.len() - 200;
        seen.drain(0..drain);
    }
    if seen_peers.len() > 200 {
        let drain = seen_peers.len() - 200;
        seen_peers.drain(0..drain);
    }
    DiscoverySessionCursor {
        surface: surface.as_str().to_string(),
        round: current.round.wrapping_add(1),
        seen_keys: seen,
        seen_peers,
    }
}

pub fn personalize_category_keywords(
    keywords: &[(String, i64)],
    profile: &DiscoveryUserProfile,
    config: &ProductPipelineConfig,
) -> (Vec<(String, i64, f64)>, ProductPipelineReport) {
    let mut scored: Vec<(String, i64, f64)> = keywords
        .iter()
        .map(|(kw, count)| {
            let mut score = (*count as f64).ln().max(0.0) + 1.0;
            if let Some((_, affinity)) = profile
                .keyword_affinity
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(kw))
            {
                score += affinity * 3.0;
            }
            if profile.explicit_content_types.iter().any(|t| t.eq_ignore_ascii_case(kw)) {
                score += 0.2;
            }
            (kw.clone(), *count, score)
        })
        .collect();
    scored.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let report = ProductPipelineReport::healthy(config.surface).with_stage(
        "rank_keywords",
        keywords.len(),
        scored.len(),
        0,
    );
    (scored, report)
}

pub fn cursor_from_session(
    surface: ProductSurface,
    round: usize,
    seen_keys: &[String],
) -> DiscoverySessionCursor {
    DiscoverySessionCursor {
        surface: surface.as_str().to_string(),
        round,
        seen_keys: seen_keys.to_vec(),
        seen_peers: Vec::new(),
    }
}

/// 读时聚合：行为画像（推断） + 显式偏好合并（显式优先）。
pub async fn load_discovery_profile(
    storage: &dyn crate::traits::StorageRepository,
    tg_user_id: i64,
) -> DiscoveryUserProfile {
    let behavior = crate::user::load_user_behavior_profile(storage, tg_user_id, 30, 14.0).await;
    let pref = storage
        .get_user_preference(tg_user_id)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| crate::user::UserPreference {
            tg_user_id,
            ..Default::default()
        });
    let mut profile = DiscoveryUserProfile::from(behavior).merge_explicit(&pref);
    // 反馈闭环：读取用户近 30 天「不感兴趣」事件，按主体过滤发现页候选。
    let since = chrono::Utc::now() - chrono::Duration::days(30);
    let events = storage
        .list_user_traffic_events(tg_user_id, Some(since), 500)
        .await
        .unwrap_or_default();
    let mut negative_peer_ids: Vec<i64> = Vec::new();
    for event in events {
        if event.event_type != crate::traffic::TRAFFIC_EVENT_NOT_INTERESTED {
            continue;
        }
        if event.target_kind == "peer" {
            if let Ok(peer_id) = event.target_ref.trim().parse::<i64>() {
                if !negative_peer_ids.contains(&peer_id) {
                    negative_peer_ids.push(peer_id);
                }
            }
        }
    }
    profile.negative_peer_ids = negative_peer_ids;
    profile
}

/// C04: process-local discovery degradation counters for operational visibility.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryRuntimeMetrics {
    pub rounds_total: u64,
    pub degraded_rounds: u64,
    pub rankings_failures: u64,
    pub hot_keyword_failures: u64,
    pub fixed_fallbacks: u64,
    pub last_surface: Option<String>,
    pub last_reason: Option<String>,
}

static DISCOVERY_RUNTIME: LazyLock<parking_lot::Mutex<DiscoveryRuntimeMetrics>> =
    LazyLock::new(|| parking_lot::Mutex::new(DiscoveryRuntimeMetrics::default()));

/// Record one discovery surface execution and its fallback shape.
pub fn record_discovery_observation(
    surface: &str,
    degradation: &PipelineDegradation,
    rankings_failed: bool,
    hot_keyword_failed: bool,
    fixed_fallback: bool,
) {
    let mut m = DISCOVERY_RUNTIME.lock();
    m.rounds_total = m.rounds_total.saturating_add(1);
    if degradation.degraded {
        m.degraded_rounds = m.degraded_rounds.saturating_add(1);
    }
    if rankings_failed {
        m.rankings_failures = m.rankings_failures.saturating_add(1);
    }
    if hot_keyword_failed {
        m.hot_keyword_failures = m.hot_keyword_failures.saturating_add(1);
    }
    if fixed_fallback {
        m.fixed_fallbacks = m.fixed_fallbacks.saturating_add(1);
    }
    m.last_surface = Some(surface.to_string());
    m.last_reason = degradation.reason.clone();
}

pub fn discovery_runtime_metrics() -> DiscoveryRuntimeMetrics {
    DISCOVERY_RUNTIME.lock().clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(key: &str, tier: EntityTier, base: f64, peer: Option<i64>) -> RecommendationCandidate {
        RecommendationCandidate {
            stable_key: key.to_string(),
            source: "test".to_string(),
            kind: "entity".to_string(),
            title: key.to_string(),
            subtitle: None,
            tier: Some(tier),
            base_score: base,
            category: None,
            peer_id: peer,
        }
    }

    #[test]
    fn slots_follow_d4e3f2g1_then_fill_from_leftovers() {
        let mut candidates = Vec::new();
        for i in 0..6 {
            candidates.push(cand(&format!("d{i}"), EntityTier::D, 0.5, Some(-(i as i64) - 1)));
        }
        for i in 0..4 {
            candidates.push(cand(&format!("e{i}"), EntityTier::E, 0.5, Some(-(i as i64) - 100)));
        }
        for i in 0..3 {
            candidates.push(cand(&format!("f{i}"), EntityTier::F, 0.5, Some(-(i as i64) - 200)));
        }
        for i in 0..2 {
            candidates.push(cand(&format!("g{i}"), EntityTier::G, 0.5, Some(-(i as i64) - 300)));
        }
        let profile = DiscoveryUserProfile::default();
        let cursor = DiscoverySessionCursor::default();
        let cfg = ProductPipelineConfig::bot_discovery(DEFAULT_TIER_QUOTAS);
        let picked = select_slots(candidates, &profile, &cursor, &cfg);
        assert_eq!(picked.len(), 10);
        let keys: Vec<&str> = picked.iter().map(|c| c.stable_key.as_str()).collect();
        assert_eq!(&keys[0..4], &["d0", "d1", "d2", "d3"]);
        assert_eq!(&keys[4..7], &["e0", "e1", "e2"]);
        assert_eq!(&keys[7..9], &["f0", "f1"]);
        assert_eq!(&keys[9], &"g0");
    }

    #[test]
    fn missing_tiers_are_backfilled_dynamically() {
        let candidates = vec![
            cand("d0", EntityTier::D, 0.9, Some(-1)),
            cand("d1", EntityTier::D, 0.8, Some(-2)),
            cand("f0", EntityTier::F, 0.7, Some(-3)),
            cand("u0", EntityTier::Unranked, 0.95, Some(-4)),
        ];
        let profile = DiscoveryUserProfile::default();
        let cursor = DiscoverySessionCursor::default();
        let cfg = ProductPipelineConfig::bot_discovery([1, 1, 1, 1]).with_page_size(4);
        let picked = select_slots(candidates, &profile, &cursor, &cfg);
        assert_eq!(picked.len(), 4);
        let keys: Vec<&str> = picked.iter().map(|c| c.stable_key.as_str()).collect();
        assert_eq!(keys[0], "d0");
        assert!(keys.contains(&"u0") && keys.contains(&"d1") && keys.contains(&"f0"));
    }

    #[test]
    fn change_batch_penalizes_seen_entities_not_hash_reroll() {
        let candidates = vec![
            cand("a", EntityTier::D, 1.0, Some(-1)),
            cand("b", EntityTier::D, 0.9, Some(-2)),
            cand("c", EntityTier::D, 0.8, Some(-3)),
            cand("d", EntityTier::D, 0.7, Some(-4)),
        ];
        let profile = DiscoveryUserProfile::default();
        let cfg = ProductPipelineConfig::bot_discovery([2, 0, 0, 0]).with_page_size(2);
        let first = select_slots(candidates.clone(), &profile, &DiscoverySessionCursor::default(), &cfg);
        assert_eq!(first.iter().map(|c| c.stable_key.as_str()).collect::<Vec<_>>(), vec!["a", "b"]);
        let next = next_cursor(ProductSurface::BotDiscoveryEntity, &DiscoverySessionCursor::default(), &first);
        assert_eq!(next.round, 1);
        assert_eq!(next.seen_keys, vec!["a".to_string(), "b".to_string()]);
        let second = select_slots(candidates, &profile, &next, &cfg);
        let keys: Vec<&str> = second.iter().map(|c| c.stable_key.as_str()).collect();
        assert_eq!(keys, vec!["c", "d"]);
    }

    #[test]
    fn miniapp_category_keywords_follow_keyword_affinity_without_tiers() {
        let profile = DiscoveryUserProfile {
            keyword_affinity: vec![("量子计算".to_string(), 1.0)],
            ..Default::default()
        };
        let keywords = vec![
            ("AI".to_string(), 100),
            ("量子计算".to_string(), 20),
            ("影视".to_string(), 80),
        ];
        let cfg = ProductPipelineConfig::category_keyword(ProductSurface::MiniAppCategoryKeyword);
        let (ranked, report) = personalize_category_keywords(&keywords, &profile, &cfg);
        assert_eq!(report.surface, ProductSurface::MiniAppCategoryKeyword);
        assert_eq!(ranked[0].0, "量子计算");
        assert!(ranked.iter().all(|(_, _, score)| *score > 0.0));
        let (plain, _) = personalize_category_keywords(&keywords, &DiscoveryUserProfile::default(), &cfg);
        let order: Vec<&str> = plain.iter().map(|(k, _, _)| k.as_str()).collect();
        assert_eq!(order, vec!["AI", "影视", "量子计算"]);
    }

    #[test]
    fn parse_tier_quotas_accepts_only_four_non_negative_ints_with_positive_sum() {
        assert_eq!(parse_tier_quotas(&serde_json::json!([4, 3, 2, 1])), Some([4, 3, 2, 1]));
        assert_eq!(parse_tier_quotas(&serde_json::json!([0, 0, 0, 0])), None);
        assert_eq!(parse_tier_quotas(&serde_json::json!([4, 3, 2])), None);
        assert_eq!(parse_tier_quotas(&serde_json::json!([4, 3, 2, -1])), None);
        assert_eq!(parse_tier_quotas(&serde_json::json!("4,3,2,1")), None);
    }

    #[test]
    fn not_interested_peers_are_excluded_from_slots() {
        let candidates = vec![
            cand("blocked", EntityTier::D, 2.0, Some(-9)),
            cand("keep", EntityTier::D, 1.0, Some(-10)),
        ];
        let profile = DiscoveryUserProfile {
            negative_peer_ids: vec![-9],
            ..Default::default()
        };
        let cursor = DiscoverySessionCursor::default();
        let cfg = ProductPipelineConfig::bot_discovery([4, 3, 2, 1]).with_page_size(5);
        let picked = select_slots(candidates, &profile, &cursor, &cfg);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked[0].stable_key, "keep");
    }
}
