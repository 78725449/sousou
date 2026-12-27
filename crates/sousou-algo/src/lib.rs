//! 算法域入口：导出各算法模块（ads / rankings / tgcred / pipeline / query / simhash …）。

pub mod ads;
pub mod annotators;
pub mod keywords;
pub mod marks;
pub mod pipeline;
pub mod search_snapshot;
pub mod query;
pub mod resource_pool;
pub mod scoring_experiment;
pub mod simhash;
pub mod quality;
pub mod rankings;
pub mod tgcred;
pub mod vertical;
pub mod video_vertical;

pub use ads::AdAuctionEngine;
pub use sousou_core::ProductPipelineConfig;
pub use pipeline::{
    CandidateProvider, FeatureProvider, FilterPolicy, HomeMixerPipeline, LeafSearcher, PipelineMetrics, SearchCoordinator,
    ScoringPolicy, SideEffectSink, SlotPolicy,
};
pub use query::{normalize_cjk, QueryHydrator};
pub use search_snapshot::{ResolvedSearchCursor, SearchSnapshotPack, SearchSnapshotStore};
pub use simhash::{compute_simhash, hamming_distance, GLOBAL_JIEBA};
pub use quality::{content_quality, is_keyword_stuffed, QualityTier};
pub use annotators::{annotate_document, annotate_peer, AnnotatorRegistry, AudioAnnotator, FileAnnotator, PhotoAnnotator, PostAnnotator, RelationAnnotator, SafetyAnnotator, VideoQualityAnnotator};
pub use marks::badges_from_annotations;
pub use tgcred::{compute_tgcred_and_scam_risk, PeerScoreOutput};
pub use vertical::{current as current_vertical_profile, GenericProfile, VerticalProfile, VideoProfile};
pub use video_vertical::{
    compute_media_fingerprint, evaluate_video_quality, extract_media_codes, infer_nsfw_content,
    SafetySentinel, VideoQualityEval,
};
pub use resource_pool::ResourcePool;
pub use scoring_experiment::*;
