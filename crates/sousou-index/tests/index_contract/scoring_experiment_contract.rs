//! RI-07：真实 BM25 vs ConstScore+IDF 固定评测集回归；默认 ScoringPolicy 未改动。

use sousou_algo::scoring_experiment::{
    fixed_corpus, fixed_queries, ScoringExperimentMode, SCORING_EXPERIMENT_VERSION,
};
use sousou_index::run_scoring_experiment;

#[tokio::test]
async fn scoring_experiment_compares_bm25_and_const_idf_without_touching_default() {
    let bm25 = run_scoring_experiment(ScoringExperimentMode::CurrentBm25)
        .await
        .expect("BM25 experiment");
    let bm25_again = run_scoring_experiment(ScoringExperimentMode::CurrentBm25)
        .await
        .expect("BM25 experiment repeat");
    assert_eq!(bm25, bm25_again, "fixed report must be reproducible");
    assert_eq!(bm25.experiment_version, SCORING_EXPERIMENT_VERSION);
    assert_eq!(bm25.selected_mode, ScoringExperimentMode::CurrentBm25);
    assert_eq!(bm25.corpus_docs, fixed_corpus().len());
    assert_eq!(bm25.query_count, fixed_queries().len());

    let const_idf = run_scoring_experiment(ScoringExperimentMode::ShortMessageConstIdf)
        .await
        .expect("ConstScore+IDF experiment");
    assert_eq!(const_idf.selected_mode, ScoringExperimentMode::ShortMessageConstIdf);
    assert_eq!(bm25.bm25, const_idf.bm25, "selected switch must not alter baseline");
    assert_eq!(bm25.const_idf, const_idf.const_idf);
    assert!(!bm25.differences.is_empty(), "fixed set must show a ranking difference");
    assert!(
        bm25.const_idf.recall_at_k > bm25.bm25.recall_at_k,
        "const IDF should improve fixed-set Recall@k: bm25={} const={}",
        bm25.bm25.recall_at_k,
        bm25.const_idf.recall_at_k
    );
    assert!(
        bm25.const_idf.mrr > bm25.bm25.mrr,
        "const IDF should improve fixed-set MRR: bm25={} const={}",
        bm25.bm25.mrr,
        bm25.const_idf.mrr
    );
    assert!(bm25.short_long.long_docs >= 2);
    assert!(bm25.short_long.short_docs >= 1);
    let q1 = bm25
        .bm25
        .results
        .iter()
        .find(|r| r.query == "rust async tokio")
        .expect("q1");
    let c1 = bm25
        .const_idf
        .results
        .iter()
        .find(|r| r.query == "rust async tokio")
        .expect("q1 const");
    assert_ne!(q1.top_k_doc_ids, c1.top_k_doc_ids, "short/long ordering should differ");
    assert_eq!(c1.top_k_doc_ids.first().map(String::as_str), Some("rust-async-long"));
}