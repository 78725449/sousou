//! 能力数据查询层：Bot 渲染器与 MiniApp（admin 公共 API）共用的只读能力实现。
//!
//! 这里不出现 Telegram / HTML / JSON 结构，只返回领域数据结构；
//! Bot 适配器渲染成 PageView，MiniApp 适配器渲染成既有 `/api/*` 响应，
//! 两边使用同一份热搜、发现分类数据与安全过滤规则。

use chrono::Utc;
use sousou_core::discover::DomainCluster;
use sousou_core::*;
use sousou_index::SearchEngine;

pub struct HotKeywordsData {
    pub window: HotWindow,
    pub total: usize,
    pub keywords: Vec<HotKeywordRow>,
}

/// 热搜时间窗：自然热度 + 后台人工顺序 + 上期趋势 + 未成年词安全过滤 + 成人标记。
/// `limit` 是返回条数（调用方自己决定截断长度）。
pub async fn hot_keywords(engine: &SearchEngine, window: HotWindow, limit: usize) -> HotKeywordsData {
    let now = Utc::now();
    let (from, to) = window.range(now);
    // 多取一些用于 total 计数与趋势对比。
    let fetch = limit.max(300);
    let rows = engine.storage.hot_keywords(from, to, fetch).await.unwrap_or_default();
    // 自然热度 + 后台人工顺序；停用词不进入公开热搜。
    let meta = engine.storage.list_hot_keyword_meta(5000).await.unwrap_or_default();
    let rows = sousou_core::hot::merge_hot_keywords(rows, &meta, false);
    let (pfrom, pto) = window.previous_range(now);
    let previous = engine.storage.hot_keywords(pfrom, pto, fetch).await.unwrap_or_default();
    // 永不把涉及未成年的词放进热搜；其余照常统计，成人标记交给展示层筛选。
    let sanitized: Vec<(String, i64)> = rows
        .into_iter()
        .filter(|(kw, _)| {
            let compact: String = kw
                .to_lowercase()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            sousou_algo::video_vertical::explicit_minor_age(&compact).is_none()
        })
        .collect();
    let total = sanitized.len();
    let mut keywords = compute_hot_trends(sanitized, &previous);
    for row in keywords.iter_mut() {
        row.adult = sousou_algo::video_vertical::infer_nsfw_content(&row.keyword, &[]);
    }
    keywords.truncate(limit);
    HotKeywordsData { window, total, keywords }
}

pub struct DiscoverData {
    pub window: HotWindow,
    pub total: usize,
    pub clusters: Vec<DomainCluster>,
    pub unmatched: Vec<(String, i64)>,
}

/// 发现领域 = 热搜池的聚类视图：先有搜索计数，再有领域归属。
/// `per_domain` 为每个领域取前 N 个关键词 + 未归类词数量上限。
pub async fn discover_domains(
    engine: &SearchEngine,
    window: HotWindow,
    per_domain: usize,
) -> DiscoverData {
    let now = Utc::now();
    let (from, to) = window.range(now);
    let rows = engine.storage.hot_keywords(from, to, 500).await.unwrap_or_default();
    let sanitized: Vec<(String, i64)> = rows
        .into_iter()
        .filter(|(kw, _)| {
            let compact: String = kw
                .to_lowercase()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            sousou_algo::video_vertical::explicit_minor_age(&compact).is_none()
        })
        .collect();
    let total = sanitized.len();
    // 分类完全由后台编排：删空就是没有分类，不再回退到内置列表。
    let stored = engine.storage.list_hot_categories().await.unwrap_or_default();
    let mut domains: Vec<sousou_core::discover::DomainSpec> = Vec::new();
    let mut id_to_index: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    for c in stored.iter().filter(|c| c.enabled) {
        id_to_index.insert(c.id, domains.len());
        domains.push(sousou_core::discover::DomainSpec {
            emoji: c.emoji.clone(),
            name: c.name.clone(),
            keywords: c.keywords.clone(),
        });
    }
    let meta = engine.storage.list_hot_keyword_meta(5000).await.unwrap_or_default();
    let rules: Vec<sousou_core::discover::ClusterRule> = meta
        .iter()
        .map(|m| sousou_core::discover::ClusterRule {
            keyword: m.keyword.clone(),
            category_index: m.category_id.and_then(|id| id_to_index.get(&id).copied()),
            enabled: m.enabled,
            sort: m.sort as i64,
        })
        .collect();
    let (clusters, unmatched) =
        sousou_core::discover::cluster_with_rules(&sanitized, &domains, &rules, per_domain);
    DiscoverData { window, total, clusters, unmatched }
}
