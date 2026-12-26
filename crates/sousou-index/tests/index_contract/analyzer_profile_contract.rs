//! RI-04：AnalyzerProfile 版本/回退契约与固定回归集对比断言（不改变默认 profile）。

use sousou_core::*;
use sousou_index::{run_profile_benchmark, ProfileBenchReport};

fn query<'a>(report: &'a ProfileBenchReport, name: &str) -> &'a sousou_index::QueryBenchResult {
    report
        .per_query
        .iter()
        .find(|q| q.query == name)
        .unwrap_or_else(|| panic!("missing query {name} in {}", report.profile_id))
}

#[tokio::test]
async fn analyzer_profiles_are_versioned_and_compare_on_fixed_regression_set() {
    let jieba = AnalyzerProfileSpec::jieba_v1();
    let multi = AnalyzerProfileSpec::multilingual_v1();
    assert_eq!(jieba.mapping_version, LEXICAL_MAPPING_VERSION);
    assert!(multi.mapping_version > jieba.mapping_version);

    // 回退契约：未知 profile 必须显式回退默认，不启用实验行为。
    let (fallback, fell_back) = resolve_analyzer_profile(Some("unknown_profile"));
    assert!(fell_back);
    assert_eq!(fallback, AnalyzerProfileSpec::jieba_v1());
    assert_eq!(DocMapping::for_analyzer(&fallback).version, LEXICAL_MAPPING_VERSION);
    assert_eq!(
        DocMapping::for_analyzer(&fallback).analyzer_profile,
        ANALYZER_PROFILE_JIEBA_V1
    );

    let jieba_report = run_profile_benchmark(&jieba, None).await.unwrap();
    let multi_report = run_profile_benchmark(&multi, None).await.unwrap();

    assert_eq!(jieba_report.profile_id, ANALYZER_PROFILE_JIEBA_V1);
    assert_eq!(jieba_report.mapping_version, LEXICAL_MAPPING_VERSION);
    assert_eq!(jieba_report.tokenizer, LEXICAL_TOKENIZER);
    assert_eq!(multi_report.profile_id, ANALYZER_PROFILE_MULTILINGUAL_V1);
    assert_eq!(multi_report.mapping_version, LEXICAL_MAPPING_VERSION_MULTILINGUAL_V1);
    assert_eq!(jieba_report.corpus_docs, multi_report.corpus_docs);
    assert_eq!(jieba_report.queries, multi_report.queries);

    assert!(
        multi_report.recall_at_5 >= jieba_report.recall_at_5 + 0.3,
        "fixed set should show multilingual recall gain: jieba={} multi={}",
        jieba_report.recall_at_5,
        multi_report.recall_at_5
    );
    assert!(
        multi_report.mrr > jieba_report.mrr,
        "fixed set should show multilingual MRR gain: jieba={} multi={}",
        jieba_report.mrr,
        multi_report.mrr
    );

    // 典型差异：CJK 子串、变音符号折叠、非 ASCII 大小写。
    assert_eq!(query(&jieba_report, "工智").recall_at_5, 0.0);
    assert_eq!(query(&multi_report, "工智").recall_at_5, 1.0);
    assert_eq!(query(&jieba_report, "cafe").recall_at_5, 0.0);
    assert_eq!(query(&multi_report, "cafe").recall_at_5, 1.0);
    assert_eq!(query(&jieba_report, "привет").recall_at_5, 0.0);
    assert_eq!(query(&multi_report, "привет").recall_at_5, 1.0);
    assert_eq!(query(&multi_report, "resume").recall_at_5, 1.0);

    // 默认 profile 不走实验目录后缀；实验 profile 必须隔离。
    assert_eq!(jieba.effective_index_dir("/data/idx"), "/data/idx");
    assert!(multi.effective_index_dir("/data/idx").ends_with(".analyzer-multilingual_v1"));
}