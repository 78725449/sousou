//! 用户信号与画像领域层：
//! - 显式偏好 `UserPreference`（用户可编辑、可清空）；
//! - 行为推断 `UserBehaviorProfile`（读时从 `search_tasks` / `traffic_events` 聚合，不建平行事件流）；
//! - 统一信号投影 `UserSignal`、会话游标 `UserSession`、已看基础 `UserSeenState`。

use crate::keyword::normalize_keyword;
use crate::models::{IndexedDocument, SearchTask};
use crate::traffic::{
    TrafficEvent, TRAFFIC_EVENT_CLICK, TRAFFIC_EVENT_CONTENT_OPEN, TRAFFIC_EVENT_IMPRESSION,
    TRAFFIC_EVENT_INLINE_CHOSEN, TRAFFIC_EVENT_MINAPP_LIKE, TRAFFIC_EVENT_MINAPP_RESULT_OPEN,
};
use crate::traits::StorageRepository;
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

fn default_notifications_enabled() -> bool {
    true
}

/// 显式偏好：城市 / 领域 / 内容类型 / 语言 / 日报订阅 / 非关键通知开关。与行为推断分开存储、合并使用。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UserPreference {
    pub tg_user_id: i64,
    #[serde(default)]
    pub city: String,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default)]
    pub content_types: Vec<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub digest_subscribed: bool,
    /// 非关键通知（日报 / 营销 / 推荐）总开关；账号与交易类关键通知不受它影响。
    #[serde(default = "default_notifications_enabled")]
    pub notifications_enabled: bool,
    pub updated_at: Option<DateTime<Utc>>,
}

impl Default for UserPreference {
    fn default() -> Self {
        Self {
            tg_user_id: 0,
            city: String::new(),
            domains: Vec::new(),
            content_types: Vec::new(),
            languages: Vec::new(),
            digest_subscribed: false,
            notifications_enabled: true,
            updated_at: None,
        }
    }
}

/// 归一化显式偏好：去空白、去重、领域/类型/语言统一小写。
pub fn normalize_user_preference(mut pref: UserPreference) -> UserPreference {
    fn clean(values: Vec<String>, lower: bool) -> Vec<String> {
        let mut out = Vec::new();
        for raw in values {
            let item = if lower {
                raw.trim().to_ascii_lowercase()
            } else {
                raw.trim().to_string()
            };
            if !item.is_empty() && !out.contains(&item) {
                out.push(item);
            }
        }
        out
    }
    pref.city = pref.city.trim().to_string();
    pref.domains = clean(pref.domains, true);
    pref.content_types = clean(pref.content_types, true);
    pref.languages = clean(pref.languages, true);
    pref
}

/// 统一用户信号：由 `search_tasks`（发起搜索）与 `traffic_events`（曝光/点击/打开/点赞）投影而来。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct UserSignal {
    /// search | impression | click | content_open | inline_chosen | miniapp_like | other
    pub kind: String,
    #[serde(default)]
    pub keyword: String,
    #[serde(default)]
    pub doc_id: Option<String>,
    #[serde(default)]
    pub peer_id: Option<i64>,
    #[serde(default)]
    pub doc_kind: Option<String>,
    #[serde(default)]
    pub surface: String,
    pub weight: f64,
    pub occurred_at: DateTime<Utc>,
}

/// 行为推断画像：按时间衰减聚合分类 / 关键词 / 主体亲和；显式偏好不写进这里。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserBehaviorProfile {
    pub tg_user_id: i64,
    pub window_days: i64,
    pub half_life_days: f64,
    /// 分类亲和 share 0..1（正向互动按时间衰减后归一化）
    #[serde(default)]
    pub category_affinity: HashMap<String, f64>,
    /// 关键词亲和 top-N（归一化到 0..1，按分数降序）
    #[serde(default)]
    pub keyword_affinity: Vec<(String, f64)>,
    /// 主体亲和 top-N（归一化到 0..1，按分数降序）
    #[serde(default)]
    pub peer_affinity: Vec<(i64, f64)>,
    /// 成人偏好 share 0..1（平滑；0.5 表示无历史）
    pub adult_affinity: f64,
    #[serde(default)]
    pub signal_count: usize,
    pub computed_at: DateTime<Utc>,
}

impl Default for UserBehaviorProfile {
    fn default() -> Self {
        Self {
            tg_user_id: 0,
            window_days: 30,
            half_life_days: 14.0,
            category_affinity: HashMap::new(),
            keyword_affinity: Vec::new(),
            peer_affinity: Vec::new(),
            adult_affinity: 0.5,
            signal_count: 0,
            computed_at: Utc::now(),
        }
    }
}

/// 会话游标（换一批 / 分页去重；共享存储，后续多节点共享）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct UserSession {
    pub tg_user_id: i64,
    pub surface: String,
    #[serde(default)]
    pub round: usize,
    #[serde(default)]
    pub seen_keys: Vec<String>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// 已看基础：从统一事件投影（曝光/点击/打开/点赞过的文档、主体与关键词）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct UserSeenState {
    pub tg_user_id: i64,
    #[serde(default)]
    pub seen_doc_ids: Vec<String>,
    #[serde(default)]
    pub seen_peer_ids: Vec<i64>,
    #[serde(default)]
    pub seen_keywords: Vec<String>,
}

pub fn signal_weight_for_event(event_type: &str) -> f64 {
    match event_type {
        TRAFFIC_EVENT_MINAPP_LIKE => 2.5,
        TRAFFIC_EVENT_INLINE_CHOSEN | TRAFFIC_EVENT_CLICK => 2.0,
        TRAFFIC_EVENT_CONTENT_OPEN => 1.5,
        "search" => 1.0,
        // MiniApp 结果打开仅用于可观测漏斗，不进入学习信号。
        TRAFFIC_EVENT_MINAPP_RESULT_OPEN => 0.0,
        // 曝光只是触达，不代表偏好；保留极小权重用于统一投影/计数
        TRAFFIC_EVENT_IMPRESSION => 0.05,
        _ => 0.2,
    }
}

fn event_time(event: &TrafficEvent) -> DateTime<Utc> {
    event.occurred_at.or(event.received_at).unwrap_or_else(Utc::now)
}

fn event_keyword(event: &TrafficEvent) -> String {
    if !event.query_norm.trim().is_empty() {
        normalize_keyword(&event.query_norm)
    } else {
        normalize_keyword(&event.matched_keyword_norm)
    }
}

/// 把 `search_tasks` 与 `traffic_events` 投影为统一 `UserSignal` 列表（按时间倒序）。
pub fn project_user_signals(
    tg_user_id: i64,
    tasks: &[SearchTask],
    events: &[TrafficEvent],
) -> Vec<UserSignal> {
    let mut out = Vec::new();
    for task in tasks {
        if task.tg_user_id.is_some_and(|id| id != tg_user_id) {
            continue;
        }
        let keyword = normalize_keyword(&task.keyword);
        if keyword.is_empty() {
            continue;
        }
        out.push(UserSignal {
            kind: "search".to_string(),
            keyword,
            doc_id: None,
            peer_id: None,
            doc_kind: None,
            surface: "search".to_string(),
            weight: 1.0,
            occurred_at: task
                .created_at
                .or(task.finished_at)
                .or(task.updated_at)
                .unwrap_or_else(Utc::now),
        });
    }
    for event in events {
        if event.tg_user_id != Some(tg_user_id) {
            continue;
        }
        let weight = signal_weight_for_event(&event.event_type);
        if weight <= 0.0 {
            continue;
        }
        let doc_id = if event.target_kind == "doc" && !event.target_ref.trim().is_empty() {
            Some(event.target_ref.clone())
        } else {
            None
        };
        out.push(UserSignal {
            kind: event.event_type.clone(),
            keyword: event_keyword(event),
            doc_id,
            peer_id: None,
            doc_kind: None,
            surface: event.surface.clone(),
            weight,
            occurred_at: event_time(event),
        });
    }
    out.sort_by(|a, b| b.occurred_at.cmp(&a.occurred_at));
    out
}

fn top_normalized<K: Ord + Clone>(map: HashMap<K, f64>, limit: usize) -> Vec<(K, f64)> {
    let max = map.values().copied().fold(0.0f64, f64::max);
    let mut rows: Vec<(K, f64)> = map
        .into_iter()
        .map(|(k, v)| (k, if max > 0.0 { v / max } else { 0.0 }))
        .collect();
    rows.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows.truncate(limit);
    rows
}

/// `build_user_behavior_profile` 的入参（§5.3 T4：8 参收成 1 个 request）。
pub struct UserBehaviorProfileInput<'a> {
    pub tg_user_id: i64,
    pub tasks: &'a [SearchTask],
    pub events: &'a [TrafficEvent],
    pub docs: &'a HashMap<String, IndexedDocument>,
    pub adult_affinity: f64,
    pub window_days: i64,
    pub half_life_days: f64,
    pub now: DateTime<Utc>,
}

/// 纯函数：由任务、事件、文档元数据构造行为推断画像（无 I/O，便于测试与回放）。
pub fn build_user_behavior_profile(input: &UserBehaviorProfileInput<'_>) -> UserBehaviorProfile {
    let &UserBehaviorProfileInput {
        tg_user_id,
        tasks,
        events,
        ref docs,
        adult_affinity,
        window_days,
        half_life_days,
        now,
    } = input;
    let window_days = window_days.max(1);
    let half_life_days = half_life_days.max(0.5);
    let decay = |at: DateTime<Utc>| -> f64 {
        let age_days = (now - at).num_seconds().max(0) as f64 / 86_400.0;
        0.5f64.powf(age_days / half_life_days)
    };

    let mut category_weights: HashMap<String, f64> = HashMap::new();
    let mut keyword_weights: HashMap<String, f64> = HashMap::new();
    let mut peer_weights: HashMap<i64, f64> = HashMap::new();
    let mut signal_count = 0usize;

    for task in tasks {
        if task.tg_user_id.is_some_and(|id| id != tg_user_id) {
            continue;
        }
        let keyword = normalize_keyword(&task.keyword);
        if keyword.is_empty() {
            continue;
        }
        let at = task
            .created_at
            .or(task.finished_at)
            .or(task.updated_at)
            .unwrap_or(now);
        if now - at > Duration::days(window_days) {
            continue;
        }
        *keyword_weights.entry(keyword).or_insert(0.0) += decay(at);
        signal_count += 1;
    }

    for event in events {
        if event.tg_user_id != Some(tg_user_id) {
            continue;
        }
        let at = event_time(event);
        if now - at > Duration::days(window_days) {
            continue;
        }
        let weight = signal_weight_for_event(&event.event_type) * decay(at);
        if weight <= 0.0 {
            continue;
        }
        let kind_name = event.event_type.as_str();
        if kind_name != TRAFFIC_EVENT_IMPRESSION {
            let keyword = event_keyword(event);
            if !keyword.is_empty() {
                *keyword_weights.entry(keyword).or_insert(0.0) += weight * 0.5;
            }
        }
        if event.target_kind == "doc" && !event.target_ref.trim().is_empty() {
            if let Some(doc) = docs.get(&event.target_ref) {
                let positive = matches!(
                    kind_name,
                    TRAFFIC_EVENT_CLICK
                        | TRAFFIC_EVENT_CONTENT_OPEN
                        | TRAFFIC_EVENT_INLINE_CHOSEN
                        | TRAFFIC_EVENT_MINAPP_LIKE
                );
                if positive {
                    *category_weights
                        .entry(doc.doc_kind.as_str().to_string())
                        .or_insert(0.0) += weight;
                    *peer_weights.entry(doc.peer_id).or_insert(0.0) += weight;
                }
            }
        }
        signal_count += 1;
    }

    let total_category: f64 = category_weights.values().sum();
    let category_affinity = if total_category > 0.0 {
        category_weights
            .into_iter()
            .map(|(k, v)| (k, v / total_category))
            .collect()
    } else {
        HashMap::new()
    };

    UserBehaviorProfile {
        tg_user_id,
        window_days,
        half_life_days,
        category_affinity,
        keyword_affinity: top_normalized(keyword_weights, 20),
        peer_affinity: top_normalized(peer_weights, 20),
        adult_affinity,
        signal_count,
        computed_at: now,
    }
}

/// 读时聚合：拉取用户任务 + 统一事件 + 文档元数据后构造行为画像（不写第二份事件库）。
pub async fn load_user_behavior_profile(
    storage: &dyn StorageRepository,
    tg_user_id: i64,
    window_days: i64,
    half_life_days: f64,
) -> UserBehaviorProfile {
    let now = Utc::now();
    let window_days = window_days.max(1);
    let since = now - Duration::days(window_days);
    let tasks = storage
        .list_search_tasks_for_user(tg_user_id, 200)
        .await
        .unwrap_or_default();
    let events = storage
        .list_user_traffic_events(tg_user_id, Some(since), 500)
        .await
        .unwrap_or_default();
    let doc_ids: Vec<String> = events
        .iter()
        .filter(|e| e.target_kind == "doc" && !e.target_ref.trim().is_empty())
        .map(|e| e.target_ref.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let docs = if doc_ids.is_empty() {
        HashMap::new()
    } else {
        storage.get_documents_batch(&doc_ids).await.unwrap_or_default()
    };
    let adult_affinity = storage.get_adult_affinity(tg_user_id).await.unwrap_or(0.5);
    build_user_behavior_profile(&UserBehaviorProfileInput {
        tg_user_id,
        tasks: &tasks,
        events: &events,
        docs: &docs,
        adult_affinity,
        window_days,
        half_life_days,
        now,
    })
}

/// 纯函数：由统一事件与文档元数据构造已看基础。
pub fn build_user_seen_state(
    tg_user_id: i64,
    events: &[TrafficEvent],
    docs: &HashMap<String, IndexedDocument>,
) -> UserSeenState {
    let mut seen_docs: HashSet<String> = HashSet::new();
    let mut seen_peers: HashSet<i64> = HashSet::new();
    let mut seen_keywords: HashSet<String> = HashSet::new();
    for event in events {
        if event.tg_user_id != Some(tg_user_id) {
            continue;
        }
        if event.target_kind == "doc" && !event.target_ref.trim().is_empty() {
            let positive = matches!(
                event.event_type.as_str(),
                TRAFFIC_EVENT_IMPRESSION
                    | TRAFFIC_EVENT_CLICK
                    | TRAFFIC_EVENT_CONTENT_OPEN
                    | TRAFFIC_EVENT_INLINE_CHOSEN
                    | TRAFFIC_EVENT_MINAPP_LIKE
            );
            if positive {
                seen_docs.insert(event.target_ref.clone());
                if let Some(doc) = docs.get(&event.target_ref) {
                    seen_peers.insert(doc.peer_id);
                }
            }
        }
        let keyword = event_keyword(event);
        if !keyword.is_empty() {
            seen_keywords.insert(keyword);
        }
    }
    let mut seen_doc_ids: Vec<String> = seen_docs.into_iter().collect();
    seen_doc_ids.sort();
    let mut seen_peer_ids: Vec<i64> = seen_peers.into_iter().collect();
    seen_peer_ids.sort_unstable();
    let mut seen_keywords: Vec<String> = seen_keywords.into_iter().collect();
    seen_keywords.sort();
    UserSeenState {
        tg_user_id,
        seen_doc_ids,
        seen_peer_ids,
        seen_keywords,
    }
}

/// 读时构造已看基础（窗口内统一事件 + 文档元数据）。
pub async fn load_user_seen_state(
    storage: &dyn StorageRepository,
    tg_user_id: i64,
    window_days: i64,
) -> UserSeenState {
    let since = Utc::now() - Duration::days(window_days.max(1));
    let events = storage
        .list_user_traffic_events(tg_user_id, Some(since), 500)
        .await
        .unwrap_or_default();
    let doc_ids: Vec<String> = events
        .iter()
        .filter(|e| e.target_kind == "doc" && !e.target_ref.trim().is_empty())
        .map(|e| e.target_ref.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let docs = if doc_ids.is_empty() {
        HashMap::new()
    } else {
        storage.get_documents_batch(&doc_ids).await.unwrap_or_default()
    };
    build_user_seen_state(tg_user_id, &events, &docs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::DocKind;
    use chrono::TimeZone;

    fn doc(id: &str, peer_id: i64, kind: DocKind) -> IndexedDocument {
        IndexedDocument {
            doc_id: id.to_string(),
            doc_kind: kind,
            peer_id,
            peer_username: None,
            peer_title: String::new(),
            message_id: None,
            url: String::new(),
            title: String::new(),
            body: String::new(),
            media_codes: vec![],
            media_meta: Default::default(),
            media_fingerprint: 0,
            is_nsfw: false,
            has_vector: false,
            tier: String::new(),
            status: "indexed".into(),
            gate_reason: String::new(),
            views: 0,
            forwards: 0,
            replies: 0,
            reactions: 0,            impressions: 0,
            clicks: 0,
            simhash: 0,
            published_at: Utc::now(),
            indexed_at: Utc::now(),
        }
    }

    fn task(uid: i64, keyword: &str, at: DateTime<Utc>) -> SearchTask {
        SearchTask {
            tg_user_id: Some(uid),
            keyword: keyword.to_string(),
            created_at: Some(at),
            ..Default::default()
        }
    }

    fn event(uid: i64, kind: &str, doc_id: &str, keyword: &str, at: DateTime<Utc>) -> TrafficEvent {
        TrafficEvent {
            event_type: kind.to_string(),
            occurred_at: Some(at),
            tg_user_id: Some(uid),
            target_kind: "doc".to_string(),
            target_ref: doc_id.to_string(),
            query_norm: keyword.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn explicit_preference_normalization_trims_and_dedupes() {
        let pref = normalize_user_preference(UserPreference {
            tg_user_id: 7,
            city: "  上海 ".into(),
            domains: vec![" AI ".into(), "ai".into(), "".into()],
            content_types: vec!["Video".into(), " video ".into(), "Photo".into()],
            languages: vec!["ZH".into(), "zh".into(), "en".into()],
            digest_subscribed: true,
            notifications_enabled: true,
            updated_at: None,
        });
        assert_eq!(pref.city, "上海");
        assert_eq!(pref.domains, vec!["ai"]);
        assert_eq!(pref.content_types, vec!["video", "photo"]);
        assert_eq!(pref.languages, vec!["zh", "en"]);
        assert!(pref.digest_subscribed);
        assert!(pref.notifications_enabled);
    }

    #[test]
    fn behavior_profile_decays_old_signals_and_keeps_layers_separate() {
        let now = Utc.with_ymd_and_hms(2026, 12, 21, 0, 0, 0).unwrap();
        let recent = now - Duration::days(1);
        let old = now - Duration::days(40); // 超出 30 天窗口，应被忽略
        let docs = HashMap::from([
            ("d-video".to_string(), doc("d-video", -11, DocKind::Video)),
            ("d-photo".to_string(), doc("d-photo", -12, DocKind::Photo)),
        ]);
        let tasks = vec![
            task(42, "量子计算", recent),
            task(42, "量子计算", recent - Duration::days(7)),
            task(42, "旧关键词", old),
            task(99, "别的用户", recent),
        ];
        let events = vec![
            event(42, TRAFFIC_EVENT_CLICK, "d-video", "量子计算", recent),
            event(42, TRAFFIC_EVENT_IMPRESSION, "d-photo", "", recent),
            event(42, TRAFFIC_EVENT_CLICK, "d-video", "量子计算", old),
        ];
        let profile = build_user_behavior_profile(&UserBehaviorProfileInput {
            tg_user_id: 42,
            tasks: &tasks,
            events: &events,
            docs: &docs,
            adult_affinity: 0.7,
            window_days: 30,
            half_life_days: 14.0,
            now,
        });
        assert_eq!(profile.adult_affinity, 0.7);
        // 只有 video 有正向互动；photo 只有曝光不计入分类亲和
        assert_eq!(profile.category_affinity.get("video").copied(), Some(1.0));
        assert!(!profile.category_affinity.contains_key("photo"));
        assert_eq!(profile.keyword_affinity[0].0, "量子计算");
        assert_eq!(profile.keyword_affinity[0].1, 1.0);
        assert!(!profile.keyword_affinity.iter().any(|(k, _)| k == "旧关键词"));
        assert_eq!(profile.peer_affinity[0].0, -11);
        assert_eq!(profile.signal_count, 4, "2 recent tasks + 2 recent events");
    }

    #[test]
    fn new_semantic_events_keep_positive_signal_weights() {
        assert_eq!(signal_weight_for_event(TRAFFIC_EVENT_INLINE_CHOSEN), 2.0);
        assert_eq!(signal_weight_for_event(TRAFFIC_EVENT_MINAPP_LIKE), 2.5);
        assert_eq!(signal_weight_for_event(TRAFFIC_EVENT_MINAPP_RESULT_OPEN), 0.0);
    }

    #[test]
    fn signal_projection_and_seen_state_share_one_event_source() {
        let now = Utc::now();
        let docs = HashMap::from([("d1".to_string(), doc("d1", -21, DocKind::Post))]);
        let tasks = vec![task(5, "Rust 教程", now)];
        let events = vec![
            event(5, TRAFFIC_EVENT_IMPRESSION, "d1", "Rust 教程", now),
            event(5, TRAFFIC_EVENT_CLICK, "d1", "Rust 教程", now),
            event(6, TRAFFIC_EVENT_CLICK, "d1", "别家", now),
        ];
        let signals = project_user_signals(5, &tasks, &events);
        assert_eq!(signals.len(), 3);
        assert!(signals.iter().any(|s| s.kind == "search" && s.keyword == "rust 教程"));
        assert!(signals.iter().any(|s| s.kind == TRAFFIC_EVENT_CLICK && s.doc_id.as_deref() == Some("d1")));
        let seen = build_user_seen_state(5, &events, &docs);
        assert_eq!(seen.seen_doc_ids, vec!["d1"]);
        assert_eq!(seen.seen_peer_ids, vec![-21]);
        assert_eq!(seen.seen_keywords, vec!["rust 教程"]);
    }
}