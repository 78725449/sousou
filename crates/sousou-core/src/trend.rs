//! RI-06：供需趋势指标契约与版本化 TermGroup 词族。
//!
//! - 需求侧来源：`search_logs`；供给侧来源：`indexed_documents`（真实分母，不用 max-min+1 估算）。
//! - 两侧分别建模、分别汇总，不互相替代，也不改动当前热榜或排序公式。
//! - `TermGroup` 是版本化 taxonomy/词典对象；当前由内置 v1 种子提供，后续可接运营编辑层。

use crate::keyword::normalize_keyword;
use crate::models::HotWindow;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

pub const TREND_ALGORITHM_VERSION: &str = "trend_metric_v1";
pub const TERM_GROUP_REGISTRY_VERSION: u32 = 1;
pub const DEMAND_TREND_SOURCE: &str = "search_logs";
pub const SUPPLY_TREND_SOURCE: &str = "indexed_documents";

/// 时间窗元数据（与报告一起返回，保证同一窗口/来源可复算）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrendWindow {
    pub code: String,
    pub label: String,
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub days: i64,
}

impl TrendWindow {
    pub fn from_hot_window(window: HotWindow, now: DateTime<Utc>) -> Self {
        let (from, to) = window.range(now);
        Self {
            code: window.code().to_string(),
            label: window.label().to_string(),
            from,
            to,
            days: window.days_span(),
        }
    }
}

/// 版本化词族：规范词、别名、翻译/转写、语言与文字系统、来源。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermGroup {
    pub id: String,
    pub canonical: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub translations: Vec<String>,
    #[serde(default)]
    pub transliterations: Vec<String>,
    pub language: String,
    pub script: String,
    pub version: u32,
    pub source: String,
}

impl TermGroup {
    pub fn all_terms(&self) -> Vec<&str> {
        let mut out = Vec::new();
        out.push(self.canonical.as_str());
        out.extend(self.aliases.iter().map(String::as_str));
        out.extend(self.translations.iter().map(String::as_str));
        out.extend(self.transliterations.iter().map(String::as_str));
        out
    }

    pub fn normalized_terms(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for term in self.all_terms() {
            let n = normalize_keyword(term);
            if !n.is_empty() && seen.insert(n.clone()) {
                out.push(n);
            }
        }
        out
    }

    pub fn matches_normalized_text(&self, normalized_text: &str, normalized_terms: &[String]) -> bool {
        normalized_terms
            .iter()
            .any(|term| !term.is_empty() && normalized_text.contains(term))
    }
}

/// 版本化词族注册表；当前为内置只读种子，后续可由运营层提供同契约实现。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermGroupRegistry {
    pub version: u32,
    pub source: String,
    pub groups: Vec<TermGroup>,
}

impl TermGroupRegistry {
    pub fn builtin() -> Self {
        let source = "builtin_seed_v1".to_string();
        let make = |id: &str,
                    canonical: &str,
                    aliases: &[&str],
                    translations: &[&str],
                    transliterations: &[&str],
                    language: &str,
                    script: &str| TermGroup {
            id: id.to_string(),
            canonical: canonical.to_string(),
            aliases: aliases.iter().map(|s| s.to_string()).collect(),
            translations: translations.iter().map(|s| s.to_string()).collect(),
            transliterations: transliterations.iter().map(|s| s.to_string()).collect(),
            language: language.to_string(),
            script: script.to_string(),
            version: TERM_GROUP_REGISTRY_VERSION,
            source: source.clone(),
        };
        Self {
            version: TERM_GROUP_REGISTRY_VERSION,
            source: source.clone(),
            groups: vec![
                make("subtitle_zh", "中文字幕", &["中字", "字幕"], &["chinese subtitles", "subtitles"], &[], "zh", "Hans"),
                make("video_hd", "高清", &["1080p", "4k", "蓝光"], &["hd", "high definition"], &[], "zh", "Hans"),
                make("video_uncensored", "无码", &["步兵", "流出"], &["uncensored", "leaked"], &[], "zh", "Hans"),
                make("video_collection", "合集", &["打包", "全集"], &["collection", "pack"], &[], "zh", "Hans"),
                make(
                    "quant_trading",
                    "量化交易",
                    &["量化", "网格策略", "高频交易"],
                    &["quantitative trading", "grid trading", "high frequency trading"],
                    &[],
                    "zh",
                    "Hans",
                ),
                make("rust_async", "Rust 异步", &["rust", "tokio", "系统编程"], &["async rust"], &[], "en", "Latn"),
                make(
                    "telegram_search",
                    "Telegram 搜索",
                    &["电报搜索", "tg 搜索"],
                    &["telegram search"],
                    &["dianbao sousuo"],
                    "zh",
                    "Hans",
                ),
            ],
        }
    }

    pub fn find_exact(&self, term: &str) -> Option<&TermGroup> {
        let wanted = normalize_keyword(term);
        if wanted.is_empty() {
            return None;
        }
        self.groups.iter().find(|group| {
            group
                .all_terms()
                .iter()
                .any(|candidate| normalize_keyword(candidate) == wanted)
        })
    }

    pub fn matching_groups(&self, text: &str) -> Vec<&TermGroup> {
        let text = normalize_keyword(text);
        if text.is_empty() {
            return Vec::new();
        }
        self.groups
            .iter()
            .filter(|group| {
                let terms = group.normalized_terms();
                group.matches_normalized_text(&text, &terms)
            })
            .collect()
    }

    /// 受控查询扩展：只返回候选词，不自动注入搜索请求。
    pub fn controlled_expand(&self, query: &str) -> Vec<String> {
        let normalized_query = normalize_keyword(query);
        if normalized_query.is_empty() {
            return Vec::new();
        }
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for group in self.matching_groups(query) {
            for term in group.all_terms() {
                let normalized = normalize_keyword(term);
                if normalized.is_empty()
                    || normalized_query.contains(&normalized)
                    || !seen.insert(normalized)
                {
                    continue;
                }
                out.push(term.to_string());
            }
        }
        out
    }

    pub fn seed_terms(&self, limit: usize) -> Vec<String> {
        self.groups
            .iter()
            .take(limit)
            .map(|group| group.canonical.clone())
            .collect()
    }

    pub fn content_group_queries(&self) -> Vec<ContentTermGroupQuery> {
        self.groups
            .iter()
            .map(|group| ContentTermGroupQuery {
                group_id: group.id.clone(),
                terms: group.normalized_terms(),
            })
            .collect()
    }
}

pub fn builtin_term_group_registry() -> TermGroupRegistry {
    TermGroupRegistry::builtin()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchTermCount {
    pub term: String,
    pub searches: u64,
    pub zero_results: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentTermGroupQuery {
    pub group_id: String,
    pub terms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentTermMatchCount {
    pub group_id: String,
    pub matched_docs: u64,
    pub matched_peers: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ContentTermCounts {
    pub total_docs: u64,
    pub total_peers: u64,
    pub groups: Vec<ContentTermMatchCount>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrendSide {
    Demand,
    Supply,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrendMetric {
    pub name: String,
    pub side: TrendSide,
    pub value: Option<f64>,
    pub numerator: u64,
    pub denominator: u64,
    pub sample_size: u64,
    pub window: TrendWindow,
    pub sources: Vec<String>,
    pub formula_version: String,
}

/// `TrendMetric::new` 的入参（§5.3 T4：6 参收成 1 个 request）。
pub struct TrendMetricInput<'a> {
    pub name: &'a str,
    pub side: TrendSide,
    pub numerator: u64,
    pub denominator: u64,
    pub window: &'a TrendWindow,
    pub sources: &'a [&'a str],
}

impl TrendMetric {
    pub fn new(input: &TrendMetricInput<'_>) -> Self {
        let TrendMetricInput {
            name,
            side,
            numerator,
            denominator,
            window,
            sources,
        } = input;
        let numerator = *numerator;
        let denominator = *denominator;
        let side = *side;
        let value = if denominator == 0 {
            None
        } else {
            Some(numerator as f64 / denominator as f64)
        };
        Self {
            name: name.to_string(),
            side,
            value,
            numerator,
            denominator,
            sample_size: denominator,
            window: (*window).clone(),
            sources: sources.iter().map(|s| s.to_string()).collect(),
            formula_version: TREND_ALGORITHM_VERSION.to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrendGroupRow {
    pub group_id: String,
    pub canonical: String,
    pub aliases: Vec<String>,
    pub translations: Vec<String>,
    pub transliterations: Vec<String>,
    pub language: String,
    pub script: String,
    pub group_version: u32,
    pub group_source: String,
    pub metrics: Vec<TrendMetric>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DemandTrendSection {
    pub sources: Vec<String>,
    pub total_searches: u64,
    pub rows: Vec<TrendGroupRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SupplyTrendSection {
    pub sources: Vec<String>,
    pub total_documents: u64,
    pub total_publishers: u64,
    pub rows: Vec<TrendGroupRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrendReport {
    pub generated_at: DateTime<Utc>,
    pub window: TrendWindow,
    pub algorithm_version: String,
    pub term_group_registry_version: u32,
    pub term_group_source: String,
    pub demand: DemandTrendSection,
    pub supply: SupplyTrendSection,
}

fn row_for_group(group: &TermGroup, metrics: Vec<TrendMetric>) -> TrendGroupRow {
    TrendGroupRow {
        group_id: group.id.clone(),
        canonical: group.canonical.clone(),
        aliases: group.aliases.clone(),
        translations: group.translations.clone(),
        transliterations: group.transliterations.clone(),
        language: group.language.clone(),
        script: group.script.clone(),
        group_version: group.version,
        group_source: group.source.clone(),
        metrics,
    }
}

/// 需求侧聚合：真实分母 = 同窗口内全部非空搜索词次数。
pub fn build_demand_trend_section(
    window: &TrendWindow,
    registry: &TermGroupRegistry,
    counts: &[SearchTermCount],
) -> DemandTrendSection {
    let total_searches: u64 = counts.iter().map(|c| c.searches).sum();
    let mut rows = Vec::with_capacity(registry.groups.len());
    for group in &registry.groups {
        let terms = group.normalized_terms();
        let mut matched_searches = 0u64;
        let mut zero_searches = 0u64;
        for count in counts {
            let query = normalize_keyword(&count.term);
            if query.is_empty() || !group.matches_normalized_text(&query, &terms) {
                continue;
            }
            matched_searches = matched_searches.saturating_add(count.searches);
            zero_searches = zero_searches.saturating_add(count.zero_results);
        }
        let share = TrendMetric::new(&TrendMetricInput {
            name: "demand_search_share",
            side: TrendSide::Demand,
            numerator: matched_searches,
            denominator: total_searches,
            window,
            sources: &[DEMAND_TREND_SOURCE],
        });
        let zero_rate = TrendMetric::new(&TrendMetricInput {
            name: "demand_zero_result_rate",
            side: TrendSide::Demand,
            numerator: zero_searches,
            denominator: matched_searches,
            window,
            sources: &[DEMAND_TREND_SOURCE],
        });
        rows.push(row_for_group(group, vec![share, zero_rate]));
    }
    rows.sort_by(|a, b| {
        let an = a.metrics.first().map(|m| m.numerator).unwrap_or(0);
        let bn = b.metrics.first().map(|m| m.numerator).unwrap_or(0);
        bn.cmp(&an)
            .then_with(|| a.canonical.to_lowercase().cmp(&b.canonical.to_lowercase()))
    });
    DemandTrendSection {
        sources: vec![DEMAND_TREND_SOURCE.to_string()],
        total_searches,
        rows,
    }
}

/// 供给侧聚合：真实分母 = 同窗口内全部可索引非卡片文档/发布主体。
pub fn build_supply_trend_section(
    window: &TrendWindow,
    registry: &TermGroupRegistry,
    counts: &ContentTermCounts,
) -> SupplyTrendSection {
    let by_group: BTreeMap<&str, &ContentTermMatchCount> = counts
        .groups
        .iter()
        .map(|c| (c.group_id.as_str(), c))
        .collect();
    let mut rows = Vec::with_capacity(registry.groups.len());
    for group in &registry.groups {
        let matched = by_group.get(group.id.as_str()).copied();
        let matched_docs = matched.map(|m| m.matched_docs).unwrap_or(0);
        let matched_peers = matched.map(|m| m.matched_peers).unwrap_or(0);
        let doc_share = TrendMetric::new(&TrendMetricInput {
            name: "supply_document_share",
            side: TrendSide::Supply,
            numerator: matched_docs,
            denominator: counts.total_docs,
            window,
            sources: &[SUPPLY_TREND_SOURCE],
        });
        let publisher_share = TrendMetric::new(&TrendMetricInput {
            name: "supply_publisher_share",
            side: TrendSide::Supply,
            numerator: matched_peers,
            denominator: counts.total_peers,
            window,
            sources: &[SUPPLY_TREND_SOURCE],
        });
        rows.push(row_for_group(group, vec![doc_share, publisher_share]));
    }
    rows.sort_by(|a, b| {
        let an = a.metrics.first().map(|m| m.numerator).unwrap_or(0);
        let bn = b.metrics.first().map(|m| m.numerator).unwrap_or(0);
        bn.cmp(&an)
            .then_with(|| a.canonical.to_lowercase().cmp(&b.canonical.to_lowercase()))
    });
    SupplyTrendSection {
        sources: vec![SUPPLY_TREND_SOURCE.to_string()],
        total_documents: counts.total_docs,
        total_publishers: counts.total_peers,
        rows,
    }
}

pub fn build_trend_report(
    window: TrendWindow,
    registry: &TermGroupRegistry,
    search_counts: &[SearchTermCount],
    content_counts: &ContentTermCounts,
    generated_at: DateTime<Utc>,
) -> TrendReport {
    let demand = build_demand_trend_section(&window, registry, search_counts);
    let supply = build_supply_trend_section(&window, registry, content_counts);
    TrendReport {
        generated_at,
        window,
        algorithm_version: TREND_ALGORITHM_VERSION.to_string(),
        term_group_registry_version: registry.version,
        term_group_source: registry.source.clone(),
        demand,
        supply,
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::<Utc>::from_timestamp(secs, 0).expect("timestamp")
    }

    #[test]
    fn builtin_registry_is_versioned_and_supports_controlled_expansion() {
        let registry = builtin_term_group_registry();
        assert_eq!(registry.version, TERM_GROUP_REGISTRY_VERSION);
        assert_eq!(registry.source, "builtin_seed_v1");
        let subtitle = registry.find_exact("  中字 ").expect("subtitle group");
        assert_eq!(subtitle.canonical, "中文字幕");
        assert!(subtitle.aliases.iter().any(|a| a == "中字"));
        assert!(subtitle.translations.iter().any(|t| t == "chinese subtitles"));
        assert_eq!(subtitle.language, "zh");
        assert_eq!(subtitle.script, "Hans");
        assert_eq!(subtitle.version, TERM_GROUP_REGISTRY_VERSION);
        assert_eq!(subtitle.source, "builtin_seed_v1");
        assert_eq!(
            registry.find_exact("CHINESE SUBTITLES").map(|g| g.id.as_str()),
            Some("subtitle_zh")
        );
        let telegram = registry.find_exact("电报搜索").expect("translation/tg alias");
        assert!(!telegram.transliterations.is_empty());

        let expanded = registry.controlled_expand("中字 4K");
        assert!(expanded.iter().any(|t| t == "中文字幕"));
        assert!(expanded.iter().any(|t| t == "1080p"));
        assert!(!expanded.iter().any(|t| t == "中字" || t == "4k"));
        assert_eq!(registry.seed_terms(2), vec!["中文字幕".to_string(), "高清".to_string()]);
        assert!(registry
            .matching_groups("4K 中文字幕")
            .iter()
            .any(|g| g.id == "subtitle_zh"));
    }

    #[test]
    fn trend_metrics_merge_aliases_and_keep_demand_supply_separate() {
        let registry = builtin_term_group_registry();
        let window = TrendWindow::from_hot_window(HotWindow::SevenDays, at(1_760_000_000));
        let searches = vec![
            SearchTermCount { term: "中字".into(), searches: 5, zero_results: 1 },
            SearchTermCount { term: "中文字幕".into(), searches: 3, zero_results: 0 },
            SearchTermCount { term: "字幕".into(), searches: 2, zero_results: 1 },
            SearchTermCount { term: "其他词".into(), searches: 10, zero_results: 2 },
        ];
        let content = ContentTermCounts {
            total_docs: 100,
            total_peers: 10,
            groups: vec![ContentTermMatchCount {
                group_id: "subtitle_zh".into(),
                matched_docs: 30,
                matched_peers: 4,
            }],
        };
        let report = build_trend_report(
            window.clone(),
            &registry,
            &searches,
            &content,
            at(1_760_000_000),
        );
        assert_eq!(report.algorithm_version, TREND_ALGORITHM_VERSION);
        assert_eq!(report.term_group_registry_version, registry.version);
        assert_eq!(report.window, window);
        assert_eq!(report.demand.total_searches, 20);
        assert_eq!(report.supply.total_documents, 100);
        assert_eq!(report.supply.total_publishers, 10);

        let demand = report
            .demand
            .rows
            .iter()
            .find(|r| r.group_id == "subtitle_zh")
            .expect("subtitle demand row");
        assert!(demand.metrics.iter().all(|m| m.side == TrendSide::Demand));
        let share = demand
            .metrics
            .iter()
            .find(|m| m.name == "demand_search_share")
            .unwrap();
        assert_eq!((share.numerator, share.denominator, share.sample_size), (10, 20, 20));
        assert_eq!(share.value, Some(0.5));
        assert_eq!(share.sources, vec!["search_logs".to_string()]);
        assert_eq!(share.formula_version, TREND_ALGORITHM_VERSION);
        let zero = demand
            .metrics
            .iter()
            .find(|m| m.name == "demand_zero_result_rate")
            .unwrap();
        assert_eq!((zero.numerator, zero.denominator), (2, 10));
        assert_eq!(zero.value, Some(0.2));

        let supply = report
            .supply
            .rows
            .iter()
            .find(|r| r.group_id == "subtitle_zh")
            .expect("subtitle supply row");
        assert!(supply.metrics.iter().all(|m| m.side == TrendSide::Supply));
        let docs = supply
            .metrics
            .iter()
            .find(|m| m.name == "supply_document_share")
            .unwrap();
        assert_eq!((docs.numerator, docs.denominator), (30, 100));
        assert_eq!(docs.value, Some(0.3));
        assert_eq!(docs.sources, vec!["indexed_documents".to_string()]);
        let peers = supply
            .metrics
            .iter()
            .find(|m| m.name == "supply_publisher_share")
            .unwrap();
        assert_eq!((peers.numerator, peers.denominator), (4, 10));
        assert_eq!(peers.value, Some(0.4));

        let again = build_trend_report(window, &registry, &searches, &content, at(1_760_000_000));
        assert_eq!(report, again);
    }

    #[test]
    fn zero_denominators_produce_none_without_mixing_sides() {
        let registry = builtin_term_group_registry();
        let window = TrendWindow::from_hot_window(HotWindow::Today, at(1_760_000_000));
        let report = build_trend_report(
            window,
            &registry,
            &[],
            &ContentTermCounts::default(),
            at(1_760_000_000),
        );
        for row in &report.demand.rows {
            assert!(row.metrics.iter().all(|m| m.side == TrendSide::Demand));
            assert!(row.metrics.iter().all(|m| m.value.is_none() && m.denominator == 0));
        }
        for row in &report.supply.rows {
            assert!(row.metrics.iter().all(|m| m.side == TrendSide::Supply));
            assert!(row.metrics.iter().all(|m| m.value.is_none() && m.denominator == 0));
        }
    }
}