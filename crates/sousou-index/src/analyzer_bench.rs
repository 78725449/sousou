//! RI-04：固定回归集上的 AnalyzerProfile 可重复对比基准。
//!
//! 只用于评测/记录指标，不接入默认搜索链路；默认行为仍由 `jieba_v1` 决定。
//! 运行：`cargo run -p sousou-index --example analyzer_profile_bench`

use crate::analyzer::tokenize_with_profile;
use crate::lexical::TantivyLexicalIndex;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sousou_algo::normalize_cjk;
use sousou_core::*;
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryBenchResult {
    pub query: String,
    pub expected: Vec<String>,
    pub returned: Vec<String>,
    pub recall_at_5: f64,
    pub reciprocal_rank: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileBenchReport {
    pub profile_id: String,
    pub profile_version: u32,
    pub mapping_version: u32,
    pub tokenizer: String,
    pub corpus_docs: usize,
    pub corpus_token_count: usize,
    pub queries: usize,
    pub recall_at_5: f64,
    pub mrr: f64,
    pub avg_latency_ms: f64,
    pub p95_latency_ms: f64,
    pub index_size_bytes: Option<u64>,
    pub per_query: Vec<QueryBenchResult>,
}

#[derive(Debug, Clone)]
pub struct FixedQuery {
    pub query: &'static str,
    pub expected: &'static [&'static str],
}

fn doc(id: &str, title: &str, body: &str) -> IndexedDocument {
    IndexedDocument {
        doc_id: id.into(),
        doc_kind: DocKind::Post,
        peer_id: -900_000,
        peer_username: Some("analyzer_bench".into()),
        peer_title: "Analyzer Bench".into(),
        message_id: Some(id.len() as i64),
        url: format!("https://t.me/analyzer_bench/{id}"),
        title: title.into(),
        body: body.into(),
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
        reactions: 0,        impressions: 0,
        clicks: 0,
        simhash: 0,
        published_at: Utc::now(),
        indexed_at: Utc::now(),
    }
}

pub fn fixed_corpus() -> Vec<IndexedDocument> {
    vec![
        doc("d-cjk-ai", "人工智能教学视频", "人工智能 机器学习 深度学习 课程 视频 资源 每日更新"),
        doc("d-cjk-classic", "繁體視頻資源頻道", "繁體中文 視頻 資源 每日更新 社群"),
        doc("d-cjk-sub", "超级玛丽奥赛罗攻略", "玛丽奥 奥赛罗 完整游戏攻略视频"),
        doc("d-cafe", "Café Culture", "Café musique française résumé naïve"),
        doc("d-fr", "Résumé du cours", "résumé français pour les étudiants"),
        doc("d-cyrillic", "Привет Москва", "Привет мир новости технологии Москва"),
        doc("d-arabic", "أخبار التقنية", "أخبار التقنية والبرمجة اليوم"),
        doc("d-code", "SSNI-888 高清视频", "SSNI-888 完整版 中文字幕 高清"),
        doc("d-mixed", "AI 工具导航", "AI 工具 导航 频道 推荐 2026"),
    ]
}

pub fn fixed_queries() -> Vec<FixedQuery> {
    vec![
        FixedQuery { query: "人工智能", expected: &["d-cjk-ai"] },
        FixedQuery { query: "\"深度学习\"", expected: &["d-cjk-ai"] },
        FixedQuery { query: "工智", expected: &["d-cjk-ai"] },
        FixedQuery { query: "视频资源", expected: &["d-cjk-classic"] },
        FixedQuery { query: "丽奥", expected: &["d-cjk-sub"] },
        FixedQuery { query: "cafe", expected: &["d-cafe"] },
        FixedQuery { query: "francaise", expected: &["d-cafe"] },
        FixedQuery { query: "resume", expected: &["d-cafe", "d-fr"] },
        FixedQuery { query: "привет", expected: &["d-cyrillic"] },
        FixedQuery { query: "SSNI-888", expected: &["d-code"] },
        FixedQuery { query: "ai 工具", expected: &["d-mixed"] },
        FixedQuery { query: "التقنية", expected: &["d-arabic"] },
    ]
}

fn dir_size_bytes(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| {
            let p = entry.path();
            if p.is_dir() {
                dir_size_bytes(&p)
            } else {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            }
        })
        .sum()
}
pub async fn run_profile_benchmark(
    profile: &AnalyzerProfileSpec,
    base_dir: Option<&Path>,
) -> Result<ProfileBenchReport> {
    let corpus = fixed_corpus();
    let queries = fixed_queries();
    let base_string = base_dir.map(|p| p.to_string_lossy().to_string());
    let effective_dir = base_string
        .as_deref()
        .map(|base| profile.effective_index_dir(base));
    let index = TantivyLexicalIndex::open_with_profile(base_string.as_deref(), profile.clone())?;
    index.upsert_documents(&corpus)?;

    let corpus_token_count = corpus
        .iter()
        .map(|d| tokenize_with_profile(profile, &format!("{} {}", d.title, d.body)).len())
        .sum();
    let mut per_query = Vec::with_capacity(queries.len());
    let mut latencies: Vec<f64> = Vec::with_capacity(queries.len());
    let mut expected_total = 0usize;
    let mut matched_total = 0usize;
    let mut reciprocal_sum = 0.0f64;

    for q in &queries {
        let hydrated = HydratedQuery {
            raw_query: q.query.to_string(),
            normalized_text: normalize_cjk(q.query),
            ..Default::default()
        };
        let request = SearchRequest {
            raw_query: q.query.to_string(),
            ..Default::default()
        };
        let started = Instant::now();
        let hits = CandidateSource::retrieve(&index, &hydrated, &request, 5).await?;
        latencies.push(started.elapsed().as_secs_f64() * 1000.0);
        let returned: Vec<String> = hits.iter().map(|h| h.document.doc_id.clone()).collect();
        let expected: Vec<String> = q.expected.iter().map(|s| s.to_string()).collect();
        let matched = expected.iter().filter(|id| returned.contains(id)).count();
        expected_total += expected.len();
        matched_total += matched;
        let first_rank = expected
            .iter()
            .find_map(|id| returned.iter().position(|r| r == id))
            .map(|i| i + 1);
        let rr = first_rank.map(|r| 1.0 / r as f64).unwrap_or(0.0);
        reciprocal_sum += rr;
        per_query.push(QueryBenchResult {
            query: q.query.to_string(),
            recall_at_5: if expected.is_empty() {
                0.0
            } else {
                matched as f64 / expected.len() as f64
            },
            reciprocal_rank: rr,
            expected,
            returned,
        });
    }
    latencies.sort_by(|a, b| a.total_cmp(b));
    let avg_latency_ms = if latencies.is_empty() {
        0.0
    } else {
        latencies.iter().sum::<f64>() / latencies.len() as f64
    };
    let p95_latency_ms = if latencies.is_empty() {
        0.0
    } else {
        latencies[(latencies.len() * 95 / 100).min(latencies.len() - 1)]
    };
    Ok(ProfileBenchReport {
        profile_id: profile.id.clone(),
        profile_version: profile.version,
        mapping_version: profile.mapping_version,
        tokenizer: profile.tokenizer.clone(),
        corpus_docs: corpus.len(),
        corpus_token_count,
        queries: queries.len(),
        recall_at_5: if expected_total == 0 {
            0.0
        } else {
            matched_total as f64 / expected_total as f64
        },
        mrr: if queries.is_empty() {
            0.0
        } else {
            reciprocal_sum / queries.len() as f64
        },
        avg_latency_ms,
        p95_latency_ms,
        index_size_bytes: effective_dir.as_deref().map(|d| dir_size_bytes(Path::new(d))),
        per_query,
    })
}
