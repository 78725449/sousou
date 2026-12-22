pub mod catalog;
pub mod doc_processor;
pub mod embedder;
pub mod engine;
pub mod gate;
pub mod lexical;
pub mod ports;
pub mod seed;
pub mod vector;

pub use catalog::LocalIndexCatalog;
pub use doc_processor::{DocProcessStats, DocProcessor, ProcessDecision, ProcessedDocument, RuleDocProcessor};
pub use embedder::MultiBackendEmbedder;
pub use engine::{SearchEngine, SweepOutcome};
pub use gate::{GateDecision, GateInspection, GateReason, ValueGate};
pub use lexical::TantivyLexicalIndex;
pub use ports::{LexicalIndex, VectorIndex};
pub use vector::HybridVectorStore;
