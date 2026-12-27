//! 索引 crate 入口：声明模块并转出对外类型。

pub mod analyzer;
pub mod analyzer_bench;

pub mod catalog;
pub mod doc_processor;
pub mod embedder;
pub mod engine;
pub mod gate;
pub mod lexical;
pub mod ports;
pub mod remote_indexer;
pub mod remote_leaf;
pub mod scoring_experiment_bench;
pub mod sharded;
pub mod seed;
pub mod vector;

pub use analyzer::{analyzer_for, tokenize_jieba, tokenize_multilingual, AnalyzedToken, AnalyzerAdapter, TantivyAnalyzer};
pub use analyzer_bench::{fixed_corpus, fixed_queries, run_profile_benchmark, ProfileBenchReport, QueryBenchResult};
pub use catalog::LocalIndexCatalog;
pub use doc_processor::{DocProcessStats, DocProcessor, ProcessDecision, ProcessedDocument, RuleDocProcessor};
pub use embedder::MultiBackendEmbedder;
pub use engine::{SearchEngine, SweepOutcome};
pub use gate::{GateDecision, GateInspection, GateReason, ValueGate};
pub use lexical::TantivyLexicalIndex;
pub use ports::{IndexStatsPort, LexicalIndex, VectorIndex};
pub use remote_indexer::HttpRemoteLexicalIndex;
pub use remote_leaf::HttpRemoteLeafClient;
pub use scoring_experiment_bench::run_scoring_experiment;
pub use sharded::ShardedLexicalIndex;
pub use vector::HybridVectorStore;
