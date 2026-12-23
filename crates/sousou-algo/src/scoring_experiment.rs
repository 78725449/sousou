//! RI-07：短消息打分对照实验（离线、可切换、不改默认 ScoringPolicy）。
//!
//! 对比现有 Tantivy BM25（含字段 boost）与候选 "ConstScore + 手算 IDF" 词法排序。
//! 本模块只提供离线评测契约、固定语料与 ConstScore+IDF 公式；实际 BM25 排序由
//! `sousou-index` 的真实 Tantivy adapter 提供。两种结果只用于离线对照，不接入线上排序。

use crate::query::normalize_cjk;
use crate::simhash::GLOBAL_JIEBA;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub const SCORING_EXPERIMENT_VERSION: &str = "ri07_short_message_scoring_v1";
pub const SCORING_EXPERIMENT_ENV: &str = "SOUSOU_SCORING_EXPERIMENT";
pub const SCORING_EXPERIMENT_TOP_K: usize = 2;
pub const SHORT_DOC_MAX_CHARS: usize = 120;

/// 实验开关：只供离线评测/示例使用，`ScoringPolicy::rank` 的默认路径不读取。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScoringExperimentMode {
    CurrentBm25,
    ShortMessageConstIdf,
}

impl ScoringExperimentMode {
    pub fn code(self) -> &'static str {
        match self {
            Self::CurrentBm25 => "current_bm25",
            Self::ShortMessageConstIdf => "short_message_const_idf",
        }
    }

    pub fn from_code(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bm25" | "current" | "current_bm25" | "baseline" => Some(Self::CurrentBm25),
            "const" | "const_idf" | "short_message_const_idf" | "short_message" => {
                Some(Self::ShortMessageConstIdf)
            }
            _ => None,
        }
    }

    /// 读取离线实验开关；未设置默认 `current_bm25`，非法值显式报错。
    pub fn from_env() -> Result<Self, String> {
        match std::env::var(SCORING_EXPERIMENT_ENV) {
            Ok(raw) if !raw.trim().is_empty() => Self::from_code(&raw).ok_or_else(|| {
                format!(
                    "invalid {SCORING_EXPERIMENT_ENV}={raw}; expected current_bm25 or short_message_const_idf"
                )
            }),
            _ => Ok(Self::CurrentBm25),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExperimentDoc {
    pub id: String,
    pub title: String,
    pub peer_title: String,
    pub body: String,
}

impl ExperimentDoc {
    pub fn is_long(&self) -> bool {
        self.body.chars().count() > SHORT_DOC_MAX_CHARS
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExperimentQuery {
    pub query: String,
    pub expected: Vec<String>,
}

/// 固定离线语料：短帖/长帖 + 字段噪声，用于观察 BM25 长度归一化与 ConstScore+IDF 的差异。
pub fn fixed_corpus() -> Vec<ExperimentDoc> {
    let filler = "archive alpha beta gamma delta ".repeat(80);
    vec![
        ExperimentDoc {
            id: "rust-async-long".into(),
            title: "工程随笔".into(),
            peer_title: "Eval Hub".into(),
            body: format!("{filler} rust async tokio"),
        },
        ExperimentDoc {
            id: "filler-long".into(),
            title: "归档汇编".into(),
            peer_title: "Eval Hub".into(),
            body: filler,
        },
        ExperimentDoc {
            id: "rust-short-repeat".into(),
            title: "速记".into(),
            peer_title: "Eval Hub".into(),
            body: "rust rust rust rust rust rust".into(),
        },
        ExperimentDoc {
            id: "rust-only-body".into(),
            title: "语言笔记".into(),
            peer_title: "Eval Hub".into(),
            body: "rust ownership borrowing".into(),
        },
        ExperimentDoc {
            id: "tokio-runtime".into(),
            title: "运行指南".into(),
            peer_title: "Eval Hub".into(),
            body: "tokio async runtime scheduler".into(),
        },
        ExperimentDoc {
            id: "quantum-notes".into(),
            title: "物理笔记".into(),
            peer_title: "Eval Hub".into(),
            body: "quantum lattice notes".into(),
        },
        ExperimentDoc {
            id: "filler-short".into(),
            title: "归档列表".into(),
            peer_title: "Eval Hub".into(),
            body: "archive alpha beta".into(),
        },
    ]
}

pub fn fixed_queries() -> Vec<ExperimentQuery> {
    vec![
        ExperimentQuery {
            query: "rust async tokio".into(),
            expected: vec!["rust-async-long".into()],
        },
        ExperimentQuery {
            query: "tokio runtime".into(),
            expected: vec!["tokio-runtime".into()],
        },
        ExperimentQuery {
            query: "rust ownership".into(),
            expected: vec!["rust-only-body".into()],
        },
        ExperimentQuery {
            query: "quantum lattice".into(),
            expected: vec!["quantum-notes".into()],
        },
    ]
}

fn experiment_tokens(text: &str) -> Vec<String> {
    let normalized = normalize_cjk(text);
    let mut out = Vec::new();
    for token in GLOBAL_JIEBA.cut_for_search(&normalized, true) {
        let trimmed = token.word.trim();
        if trimmed.is_empty()
            || trimmed
                .chars()
                .all(|c| c.is_whitespace() || c.is_ascii_punctuation())
        {
            continue;
        }
        out.push(trimmed.to_string());
    }
    out
}

fn unique_tokens(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    experiment_tokens(text)
        .into_iter()
        .filter(|token| seen.insert(token.clone()))
        .collect()
}

/// 与 tg_searcher 相同的 BM25 IDF 公式，仅用于 ConstScore 手算。
pub fn compute_idf(doc_freq: u64, total_docs: u64) -> f64 {
    let n = total_docs.saturating_sub(doc_freq) as f64;
    (1.0 + (n + 0.5) / (doc_freq as f64 + 0.5)).ln()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RankedDoc {
    pub doc_id: String,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryRanking {
    pub query: String,
    pub expected: Vec<String>,
    pub ranked: Vec<RankedDoc>,
}

const FIELD_BOOSTS: [f64; 3] = [3.0, 1.8, 1.0]; // title / peer_title / body（与 Tantivy QueryParser 一致）

/// 手算 ConstScore + IDF：每命中一个查询词/字段贡献固定 IDF×字段 boost，不做 tf 饱和或长度归一化。
/// `candidate_ids` 为 BM25 召回得到的同一候选集合；不在候选集合内的文档不参与排序。
pub fn rank_const_idf(
    query: &str,
    candidate_ids: &[String],
    corpus: &[ExperimentDoc],
) -> Vec<RankedDoc> {
    let query_tokens = unique_tokens(query);
    if query_tokens.is_empty() || candidate_ids.is_empty() {
        return Vec::new();
    }
    let candidates: HashSet<&str> = candidate_ids.iter().map(String::as_str).collect();
    let doc_sets: Vec<[HashSet<String>; 3]> = corpus
        .iter()
        .map(|doc| {
            [
                experiment_tokens(&doc.title).into_iter().collect(),
                experiment_tokens(&doc.peer_title).into_iter().collect(),
                experiment_tokens(&doc.body).into_iter().collect(),
            ]
        })
        .collect();
    let mut doc_freq: [HashMap<String, u64>; 3] = [
        HashMap::new(),
        HashMap::new(),
        HashMap::new(),
    ];
    for sets in &doc_sets {
        for field in 0..3 {
            for term in &sets[field] {
                *doc_freq[field].entry(term.clone()).or_insert(0) += 1;
            }
        }
    }
    let total_docs = corpus.len() as u64;
    let mut ranked = Vec::new();
    for (index, doc) in corpus.iter().enumerate() {
        if !candidates.contains(doc.id.as_str()) {
            continue;
        }
        let mut score = 0.0;
        for term in &query_tokens {
            for field in 0..3 {
                if doc_sets[index][field].contains(term) {
                    let df = doc_freq[field].get(term).copied().unwrap_or(0);
                    if df > 0 {
                        score += compute_idf(df, total_docs) * FIELD_BOOSTS[field];
                    }
                }
            }
        }
        if score > 0.0 {
            ranked.push(RankedDoc { doc_id: doc.id.clone(), score });
        }
    }
    ranked.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.doc_id.cmp(&b.doc_id)));
    ranked
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryExperimentResult {
    pub query: String,
    pub expected: Vec<String>,
    pub ranked_doc_ids: Vec<String>,
    pub top_k_doc_ids: Vec<String>,
    pub top_k_scores: Vec<f64>,
    pub recall_at_k: f64,
    pub reciprocal_rank: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModeExperimentSummary {
    pub mode: ScoringExperimentMode,
    pub recall_at_k: f64,
    pub mrr: f64,
    pub results: Vec<QueryExperimentResult>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryDifference {
    pub query: String,
    pub expected: Vec<String>,
    pub bm25_top_k: Vec<String>,
    pub const_idf_top_k: Vec<String>,
    pub bm25_expected_rank: Option<usize>,
    pub const_idf_expected_rank: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocRankMovement {
    pub query: String,
    pub doc_id: String,
    pub is_long: bool,
    pub bm25_rank: Option<usize>,
    pub const_idf_rank: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortLongSummary {
    pub short_docs: usize,
    pub long_docs: usize,
    pub long_docs_rank_changed: usize,
    pub short_docs_rank_changed: usize,
    pub long_doc_promotions: usize,
    pub short_doc_demotions: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoringExperimentReport {
    pub experiment_version: String,
    pub selected_mode: ScoringExperimentMode,
    pub top_k: usize,
    pub corpus_docs: usize,
    pub query_count: usize,
    pub bm25: ModeExperimentSummary,
    pub const_idf: ModeExperimentSummary,
    pub differences: Vec<QueryDifference>,
    pub rank_movements: Vec<DocRankMovement>,
    pub short_long: ShortLongSummary,
}

fn expected_best_rank(ranked: &[RankedDoc], expected: &[String]) -> Option<usize> {
    ranked
        .iter()
        .enumerate()
        .find(|(_, item)| expected.iter().any(|id| id == &item.doc_id))
        .map(|(index, _)| index + 1)
}

fn summarize_mode(
    mode: ScoringExperimentMode,
    runs: &[QueryRanking],
    top_k: usize,
) -> ModeExperimentSummary {
    let mut recall_sum = 0.0;
    let mut rr_sum = 0.0;
    let mut results = Vec::with_capacity(runs.len());
    for run in runs {
        let top_k_doc_ids: Vec<String> = run
            .ranked
            .iter()
            .take(top_k)
            .map(|item| item.doc_id.clone())
            .collect();
        let top_k_scores: Vec<f64> = run
            .ranked
            .iter()
            .take(top_k)
            .map(|item| item.score)
            .collect();
        let recall = if run.expected.is_empty() {
            0.0
        } else {
            let hits = run
                .expected
                .iter()
                .filter(|id| top_k_doc_ids.iter().any(|top| top == *id))
                .count();
            hits as f64 / run.expected.len() as f64
        };
        let rr = run
            .ranked
            .iter()
            .position(|item| run.expected.iter().any(|id| id == &item.doc_id))
            .map(|index| 1.0 / (index + 1) as f64)
            .unwrap_or(0.0);
        recall_sum += recall;
        rr_sum += rr;
        results.push(QueryExperimentResult {
            query: run.query.clone(),
            expected: run.expected.clone(),
            ranked_doc_ids: run.ranked.iter().map(|item| item.doc_id.clone()).collect(),
            top_k_doc_ids,
            top_k_scores,
            recall_at_k: recall,
            reciprocal_rank: rr,
        });
    }
    let count = runs.len().max(1) as f64;
    ModeExperimentSummary {
        mode,
        recall_at_k: recall_sum / count,
        mrr: rr_sum / count,
        results,
    }
}

pub fn build_scoring_experiment_report(
    selected_mode: ScoringExperimentMode,
    top_k: usize,
    bm25_runs: Vec<QueryRanking>,
    const_idf_runs: Vec<QueryRanking>,
    corpus: &[ExperimentDoc],
) -> ScoringExperimentReport {
    let top_k = top_k.max(1);
    let bm25 = summarize_mode(ScoringExperimentMode::CurrentBm25, &bm25_runs, top_k);
    let const_idf = summarize_mode(ScoringExperimentMode::ShortMessageConstIdf, &const_idf_runs, top_k);
    let mut differences = Vec::new();
    let mut rank_movements = Vec::new();
    let long_by_id: HashMap<&str, bool> = corpus
        .iter()
        .map(|doc| (doc.id.as_str(), doc.is_long()))
        .collect();

    for bm25_run in &bm25_runs {
        let Some(const_run) = const_idf_runs.iter().find(|run| run.query == bm25_run.query) else {
            continue;
        };
        let bm25_top: Vec<String> = bm25_run
            .ranked
            .iter()
            .take(top_k)
            .map(|item| item.doc_id.clone())
            .collect();
        let const_top: Vec<String> = const_run
            .ranked
            .iter()
            .take(top_k)
            .map(|item| item.doc_id.clone())
            .collect();
        if bm25_top != const_top {
            differences.push(QueryDifference {
                query: bm25_run.query.clone(),
                expected: bm25_run.expected.clone(),
                bm25_top_k: bm25_top,
                const_idf_top_k: const_top,
                bm25_expected_rank: expected_best_rank(&bm25_run.ranked, &bm25_run.expected),
                const_idf_expected_rank: expected_best_rank(
                    &const_run.ranked,
                    &const_run.expected,
                ),
            });
        }

        let mut doc_order: Vec<&str> = Vec::new();
        for item in bm25_run.ranked.iter().chain(const_run.ranked.iter()) {
            if !doc_order.contains(&item.doc_id.as_str()) {
                doc_order.push(&item.doc_id);
            }
        }
        for doc_id in doc_order {
            let bm25_rank = bm25_run
                .ranked
                .iter()
                .position(|item| item.doc_id == doc_id)
                .map(|index| index + 1);
            let const_rank = const_run
                .ranked
                .iter()
                .position(|item| item.doc_id == doc_id)
                .map(|index| index + 1);
            if bm25_rank != const_rank {
                rank_movements.push(DocRankMovement {
                    query: bm25_run.query.clone(),
                    doc_id: doc_id.to_string(),
                    is_long: long_by_id.get(doc_id).copied().unwrap_or(false),
                    bm25_rank,
                    const_idf_rank: const_rank,
                });
            }
        }
    }

    let long_docs = corpus.iter().filter(|doc| doc.is_long()).count();
    let short_docs = corpus.len().saturating_sub(long_docs);
    let mut long_docs_rank_changed = 0usize;
    let mut short_docs_rank_changed = 0usize;
    let mut long_doc_promotions = 0usize;
    let mut short_doc_demotions = 0usize;
    for movement in &rank_movements {
        let before = movement.bm25_rank.unwrap_or(usize::MAX);
        let after = movement.const_idf_rank.unwrap_or(usize::MAX);
        if movement.is_long {
            long_docs_rank_changed += 1;
            if after < before {
                long_doc_promotions += 1;
            }
        } else {
            short_docs_rank_changed += 1;
            if after > before {
                short_doc_demotions += 1;
            }
        }
    }

    ScoringExperimentReport {
        experiment_version: SCORING_EXPERIMENT_VERSION.to_string(),
        selected_mode,
        top_k,
        corpus_docs: corpus.len(),
        query_count: bm25_runs.len(),
        bm25,
        const_idf,
        differences,
        rank_movements,
        short_long: ShortLongSummary {
            short_docs,
            long_docs,
            long_docs_rank_changed,
            short_docs_rank_changed,
            long_doc_promotions,
            short_doc_demotions,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_switch_parses_bm25_and_const_idf_variants() {
        assert_eq!(
            ScoringExperimentMode::from_code("bm25"),
            Some(ScoringExperimentMode::CurrentBm25)
        );
        assert_eq!(
            ScoringExperimentMode::from_code("short_message"),
            Some(ScoringExperimentMode::ShortMessageConstIdf)
        );
        assert_eq!(ScoringExperimentMode::from_code("unknown"), None);
        assert_eq!(ScoringExperimentMode::CurrentBm25.code(), "current_bm25");
    }

    #[test]
    fn fixed_set_has_short_and_long_docs() {
        let corpus = fixed_corpus();
        assert!(corpus.iter().any(|doc| doc.is_long()));
        assert!(corpus.iter().any(|doc| !doc.is_long()));
        assert_eq!(fixed_queries().len(), 4);
        assert!(compute_idf(1, 10) > compute_idf(5, 10));
    }

    #[test]
    fn const_idf_prefers_long_doc_matching_more_distinct_terms() {
        let corpus = fixed_corpus();
        let ids: Vec<String> = corpus.iter().map(|doc| doc.id.clone()).collect();
        let ranked = rank_const_idf("rust async tokio", &ids, &corpus);
        let order: Vec<&str> = ranked.iter().map(|r| r.doc_id.as_str()).collect();
        assert_eq!(order.first(), Some(&"rust-async-long"), "{order:?}");
        let long_pos = order.iter().position(|id| *id == "rust-async-long").unwrap();
        let short_pos = order
            .iter()
            .position(|id| *id == "rust-short-repeat")
            .expect("short repeat matched");
        assert!(long_pos < short_pos, "{order:?}");
        let contents = corpus
            .iter()
            .find(|doc| doc.id == "rust-async-long")
            .unwrap()
            .body
            .to_lowercase();
        assert!(contents.contains("rust") && contents.contains("async") && contents.contains("tokio"));
    }

    #[test]
    fn report_marks_difference_between_bm25_and_const_idf() {
        let corpus = fixed_corpus();
        let queries = fixed_queries();
        let ids: Vec<String> = corpus.iter().map(|doc| doc.id.clone()).collect();
        let mut bm25_runs = Vec::new();
        let mut const_runs = Vec::new();
        for query in &queries {
            let mut bm25_ranked: Vec<RankedDoc> = corpus
                .iter()
                .filter(|doc| match query.query.as_str() {
                    "rust async tokio" => ["rust-async-long", "rust-short-repeat", "tokio-runtime"]
                        .contains(&doc.id.as_str()),
                    "tokio runtime" => ["tokio-runtime", "rust-async-long"]
                        .contains(&doc.id.as_str()),
                    "rust ownership" => ["rust-only-body", "rust-short-repeat"]
                        .contains(&doc.id.as_str()),
                    "quantum lattice" => doc.id == "quantum-notes",
                    _ => false,
                })
                .map(|doc| RankedDoc { doc_id: doc.id.clone(), score: 1.0 })
                .collect();
            if query.query == "rust async tokio" {
                bm25_ranked = vec![
                    RankedDoc { doc_id: "rust-short-repeat".into(), score: 3.0 },
                    RankedDoc { doc_id: "tokio-runtime".into(), score: 2.0 },
                    RankedDoc { doc_id: "rust-async-long".into(), score: 1.0 },
                ];
            }
            let const_ranked = rank_const_idf(&query.query, &ids, &corpus);
            bm25_runs.push(QueryRanking {
                query: query.query.clone(),
                expected: query.expected.clone(),
                ranked: bm25_ranked,
            });
            const_runs.push(QueryRanking {
                query: query.query.clone(),
                expected: query.expected.clone(),
                ranked: const_ranked,
            });
        }
        let report = build_scoring_experiment_report(
            ScoringExperimentMode::ShortMessageConstIdf,
            SCORING_EXPERIMENT_TOP_K,
            bm25_runs,
            const_runs,
            &corpus,
        );
        assert_eq!(report.selected_mode, ScoringExperimentMode::ShortMessageConstIdf);
        assert_eq!(report.bm25.mode, ScoringExperimentMode::CurrentBm25);
        assert!(report.const_idf.recall_at_k > report.bm25.recall_at_k, "{report:?}");
        assert!(report.const_idf.mrr > report.bm25.mrr, "{report:?}");
        assert!(report.differences.iter().any(|d| d.query == "rust async tokio"));
        assert!(report
            .rank_movements
            .iter()
            .any(|m| m.query == "rust async tokio" && m.doc_id == "rust-async-long" && m.is_long));
        assert!(report.short_long.long_docs >= 2);
        assert!(report.short_long.short_docs >= 1);
    }
}