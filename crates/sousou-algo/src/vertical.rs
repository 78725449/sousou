//! Vertical profile abstraction (R-10).
//!
//! `VideoProfile` is the default and delegates to the untouched `video_vertical`
//! functions, so `VERTICAL_PROFILE=video` stays byte-identical to the P0 baseline.
//! `GenericProfile` is the neutral profile for non-video verticals.

use crate::video_vertical::{self, VideoQualityEval};
use sousou_core::{DocKind, IndexedDocument, MediaMeta};
use std::sync::OnceLock;

/// Strategy hooks that differ between verticals. Global safety (`SafetySentinel`,
/// NSFW inference) is intentionally not part of this trait.
pub trait VerticalProfile: Send + Sync {
    fn name(&self) -> &'static str;
    /// Entity keys extracted from text (e.g. media codes in the video vertical).
    fn extract_entities(&self, text: &str) -> Vec<String>;
    /// Query synonym expansion for a normalized query.
    fn synonyms(&self, normalized_query: &str) -> Vec<String>;
    /// Document quality / bait features.
    fn quality(&self, kind: DocKind, title: &str, body: &str, meta: &MediaMeta) -> VideoQualityEval;
    /// Cross-channel duplicate fingerprint (0 = not fingerprinted).
    fn fingerprint(&self, kind: DocKind, meta: &MediaMeta) -> u64;
    /// Facet filter matching; `filter_code` is `VideoSubFilter::code()` today.
    fn matches_filter(&self, doc: &IndexedDocument, filter_code: &str) -> bool;
    /// Quick filter tabs shown in the bot: (facet code, label). Empty = none.
    fn quick_filters(&self) -> Vec<(&'static str, &'static str)> {
        Vec::new()
    }
}

/// 影视垂类（默认）：完全委托 `video_vertical` 里的既有实现，行为与 P0 基线一致。
#[derive(Debug, Default)]
pub struct VideoProfile;

impl VerticalProfile for VideoProfile {
    fn name(&self) -> &'static str {
        "video"
    }

    fn extract_entities(&self, text: &str) -> Vec<String> {
        video_vertical::extract_media_codes(text)
    }

    fn synonyms(&self, normalized_query: &str) -> Vec<String> {
        video_vertical::expand_synonyms(normalized_query)
    }

    fn quality(&self, kind: DocKind, title: &str, body: &str, meta: &MediaMeta) -> VideoQualityEval {
        video_vertical::evaluate_video_quality(kind, title, body, meta)
    }

    fn fingerprint(&self, kind: DocKind, meta: &MediaMeta) -> u64 {
        video_vertical::compute_media_fingerprint(kind, meta)
    }

    fn matches_filter(&self, doc: &IndexedDocument, filter_code: &str) -> bool {
        match filter_code {
            "long" => {
                doc.doc_kind == DocKind::Video && doc.media_meta.duration_secs.unwrap_or(0) >= 900
            }
            "hd" => doc.doc_kind == DocKind::Video && doc.media_meta.is_hd_or_4k(),
            "sub" => {
                doc.doc_kind == DocKind::Video
                    && (doc.media_meta.has_chinese_sub
                        || doc.title.contains("中字")
                        || doc.body.contains("中文字幕"))
            }
            "pack" => {
                doc.media_meta.is_collection_pack
                    || doc.title.contains("合集")
                    || doc.title.contains("全集")
            }
            // "all" and any unknown code pass through.
            _ => true,
        }
    }

    fn quick_filters(&self) -> Vec<(&'static str, &'static str)> {
        vec![("long", "长片 >15分钟"), ("hd", "高清"), ("sub", "中字")]
    }
}

/// 通用垂类：不做番号归一、不做影视质量/假片惩罚、不做片源指纹。
#[derive(Debug, Default)]
pub struct GenericProfile;

impl VerticalProfile for GenericProfile {
    fn name(&self) -> &'static str {
        "generic"
    }

    fn extract_entities(&self, _text: &str) -> Vec<String> {
        Vec::new()
    }

    fn synonyms(&self, _normalized_query: &str) -> Vec<String> {
        Vec::new()
    }

    fn quality(&self, _kind: DocKind, _title: &str, _body: &str, _meta: &MediaMeta) -> VideoQualityEval {
        VideoQualityEval::default()
    }

    fn fingerprint(&self, _kind: DocKind, _meta: &MediaMeta) -> u64 {
        0
    }

    fn matches_filter(&self, _doc: &IndexedDocument, filter_code: &str) -> bool {
        filter_code.is_empty() || filter_code == "all"
    }

    fn quick_filters(&self) -> Vec<(&'static str, &'static str)> {
        Vec::new()
    }
}

static VIDEO: VideoProfile = VideoProfile;
static GENERIC: GenericProfile = GenericProfile;
static ACTIVE: OnceLock<&'static dyn VerticalProfile> = OnceLock::new();

/// Select the active profile once per process. Unknown names fall back to `video`
/// (the protected baseline).
pub fn init(name: &str) {
    let profile: &'static dyn VerticalProfile = match name.trim().to_ascii_lowercase().as_str() {
        "generic" => &GENERIC,
        _ => &VIDEO,
    };
    let _ = ACTIVE.set(profile);
}

/// The active profile. Defaults to `VideoProfile` when `init` was never called
/// (tests, embedded usage) so the baseline is preserved.
pub fn current() -> &'static dyn VerticalProfile {
    ACTIVE.get().copied().unwrap_or(&VIDEO)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sousou_core::MediaMeta;

    fn meta(duration_secs: Option<u32>, height: u32, sub: bool) -> MediaMeta {
        MediaMeta {
            duration_secs,
            file_size_bytes: None,
            width: None,
            height: Some(height),
            file_name: None,
            mime_type: None,
            has_chinese_sub: sub,
            is_collection_pack: false,
            has_direct_media: false,
            author: None,
        }
    }

    fn doc(kind: DocKind, title: &str, body: &str, meta: MediaMeta) -> IndexedDocument {
        let now = chrono::Utc::now();
        IndexedDocument {
            doc_id: "d1".into(),
            doc_kind: kind,
            peer_id: 1,
            peer_username: None,
            peer_title: "peer".into(),
            message_id: None,
            url: "https://t.me/x/1".into(),
            title: title.into(),
            body: body.into(),
            media_codes: vec![],
            media_meta: meta,
            media_fingerprint: 0,
            is_nsfw: false,
            has_vector: false,
            tier: String::new(),
            gate_reason: String::new(),
            status: sousou_core::PEER_STATUS_INDEXED.to_string(),
            views: 0,
            forwards: 0,
            replies: 0,
            reactions: 0,            impressions: 0,
            clicks: 0,
            simhash: 0,
            published_at: now,
            indexed_at: now,
        }
    }

    #[test]
    fn video_profile_delegates_to_baseline_functions() {
        assert_eq!(
            VideoProfile.extract_entities("ssni888"),
            video_vertical::extract_media_codes("ssni888")
        );
        assert_eq!(VideoProfile.synonyms("中字"), video_vertical::expand_synonyms("中字"));
        let m = meta(Some(3600), 1080, true);
        assert_eq!(
            VideoProfile.quality(DocKind::Video, "t", "b", &m).quality_score,
            video_vertical::evaluate_video_quality(DocKind::Video, "t", "b", &m).quality_score
        );
        assert_eq!(
            VideoProfile.fingerprint(DocKind::Video, &m),
            video_vertical::compute_media_fingerprint(DocKind::Video, &m)
        );
    }

    #[test]
    fn video_profile_filters_match_the_legacy_logic() {
        let d = doc(DocKind::Video, "长片 中字 合集", "", meta(Some(1000), 1080, true));
        assert!(VideoProfile.matches_filter(&d, "all"));
        assert!(VideoProfile.matches_filter(&d, "long"));
        assert!(VideoProfile.matches_filter(&d, "hd"));
        assert!(VideoProfile.matches_filter(&d, "sub"));
        assert!(VideoProfile.matches_filter(&d, "pack"));
        let post = doc(DocKind::Post, "长片 中字", "", meta(Some(4000), 1080, true));
        assert!(!VideoProfile.matches_filter(&post, "long"));
    }

    #[test]
    fn quick_filters_follow_the_profile() {
        assert_eq!(VideoProfile.quick_filters().len(), 3);
        assert!(GenericProfile.quick_filters().is_empty());
    }

    #[test]
    fn generic_profile_is_neutral() {
        let d = doc(DocKind::Video, "长片 中字", "", meta(Some(1000), 1080, true));
        assert!(GenericProfile.extract_entities("SSNI-888").is_empty());
        assert!(GenericProfile.synonyms("中字").is_empty());
        assert_eq!(GenericProfile.fingerprint(DocKind::Video, &meta(Some(3600), 1080, true)), 0);
        assert_eq!(
            GenericProfile.quality(DocKind::Video, "t", "b", &meta(Some(30), 720, false)).quality_score,
            0.0
        );
        assert!(GenericProfile.matches_filter(&d, "all"));
        assert!(!GenericProfile.matches_filter(&d, "long"));
    }
}