//! RI-07：真实 Tantivy BM25 排序 + ConstScore+IDF 离线同集对照。
//!
//! 仅在内存索引中对固定小语料运行；生产搜索/ScoringPolicy 默认路径不变。

use crate::lexical::TantivyLexicalIndex;
use sousou_algo::normalize_cjk;
use sousou_algo::scoring_experiment::{
    build_scoring_experiment_report, fixed_corpus, fixed_queries, rank_const_idf,
    QueryRanking, RankedDoc, ScoringExperimentMode, ScoringExperimentReport,
    SCORING_EXPERIMENT_TOP_K,
};
use sousou_core::*;

pub async fn run_scoring_experiment(
    selected_mode: ScoringExperimentMode,
) -> Result<ScoringExperimentReport> {
    let corpus = fixed_corpus();
    let queries = fixed_queries();
    let index = TantivyLexicalIndex::open_or_in_ram(None)?;
    let base = chrono::DateTime::<chrono::Utc>::from_timestamp(1_760_000_000, 0)
        .unwrap_or_else(chrono::Utc::now);
    let docs: Vec<IndexedDocument> = corpus
        .iter()
        .enumerate()
        .map(|(i, doc)| IndexedDocument {
            doc_id: doc.id.clone(),
            doc_kind: DocKind::Post,
            peer_id: -7_000 - i as i64,
            peer_username: Some("eval_hub".into()),
            peer_title: doc.peer_title.clone(),
            message_id: Some(i as i64 + 1),
            url: format!("https://t.me/eval_hub/{}", i + 1),
            title: doc.title.clone(),
            body: doc.body.clone(),
            media_codes: Vec::new(),
            media_meta: MediaMeta::default(),
            media_fingerprint: 0,
            is_nsfw: false,
            has_vector: false,
            tier: "E".into(),
            status: PEER_STATUS_INDEXED.into(),
            gate_reason: String::new(),
            views: 0,
            forwards: 0,
            replies: 0,
            reactions: 0,            impressions: 0,
            clicks: 0,
            simhash: 0,
            published_at: base,
            indexed_at: base,
        })
        .collect();
    index.upsert_documents(&docs)?;

    let mut bm25_runs = Vec::with_capacity(queries.len());
    let mut const_runs = Vec::with_capacity(queries.len());
    for query in &queries {
        let hydrated = HydratedQuery {
            raw_query: query.query.clone(),
            normalized_text: normalize_cjk(&query.query),
            ..Default::default()
        };
        let request = SearchRequest::default();
        let candidates =
            CandidateSource::retrieve(&index, &hydrated, &request, corpus.len()).await?;
        let candidate_ids: Vec<String> = candidates
            .iter()
            .map(|candidate| candidate.document.doc_id.clone())
            .collect();
        let mut bm25_ranked: Vec<RankedDoc> = candidates
            .iter()
            .map(|candidate| RankedDoc {
                doc_id: candidate.document.doc_id.clone(),
                score: candidate.lexical_score,
            })
            .collect();
        bm25_ranked.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.doc_id.cmp(&b.doc_id)));
        let const_ranked = rank_const_idf(&query.query, &candidate_ids, &corpus);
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
    Ok(build_scoring_experiment_report(
        selected_mode,
        SCORING_EXPERIMENT_TOP_K,
        bm25_runs,
        const_runs,
        &corpus,
    ))
}