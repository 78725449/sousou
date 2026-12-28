//! P0 golden tests for the video vertical (R-01).
//!
//! These pin the current behavior of the video-vertical helpers *before* any
//! generalization (R-10..R-13). If a refactor changes any value here, the
//! `VERTICAL_PROFILE=video` baseline has been broken.

use sousou_algo::{compute_media_fingerprint, evaluate_video_quality, extract_media_codes};
use sousou_core::{DocKind, MediaMeta};
use sousou_core::safety::{infer_nsfw_content, SafetySentinel};

fn meta(
    duration_secs: Option<u32>,
    size_mb: u64,
    height: u32,
    sub: bool,
    direct: bool,
) -> MediaMeta {
    MediaMeta {
        duration_secs,
        file_size_bytes: Some(size_mb * 1024 * 1024),
        width: None,
        height: Some(height),
        file_name: None,
        mime_type: None,
        has_chinese_sub: sub,
        is_collection_pack: false,
        has_direct_media: direct,
        author: None,
    }
}

#[test]
fn media_code_extraction_is_pinned() {
    assert_eq!(
        extract_media_codes("最新 ssni888 与 FC2 PPV 3192841"),
        vec!["FC2-PPV-3192841", "FC23192841", "SSNI-888", "SSNI888"]
    );
    assert_eq!(extract_media_codes("SSNI-888"), vec!["SSNI-888", "SSNI888"]);
    // Non-media prefixes are skipped, plain prose yields nothing.
    assert!(extract_media_codes("MP-1234").is_empty());
    assert!(extract_media_codes("hello world").is_empty());
}

#[test]
fn media_fingerprint_is_pinned() {
    // duration 3600s -> bucket 1800; height 1080 -> class 3; 1536 MiB -> bucket 48.
    let fp = compute_media_fingerprint(DocKind::Video, &meta(Some(3600), 1536, 1080, true, true));
    assert_eq!(fp, 15_290_361_267_359_172_553);
    // duration 900 -> bucket 450; height 900 -> class 2; 96 MiB -> bucket 3.
    let fp2 = compute_media_fingerprint(DocKind::Video, &meta(Some(900), 96, 900, false, true));
    assert_eq!(fp2, 8_582_558_231_308_636_433);
    // No duration / too short / non-video / no class and no size => 0.
    assert_eq!(
        compute_media_fingerprint(DocKind::Video, &meta(None, 1536, 1080, true, true)),
        0
    );
    assert_eq!(
        compute_media_fingerprint(DocKind::Video, &meta(Some(10), 1536, 1080, true, true)),
        0
    );
    assert_eq!(
        compute_media_fingerprint(DocKind::Post, &meta(Some(3600), 1536, 1080, true, true)),
        0
    );
    assert_eq!(
        compute_media_fingerprint(DocKind::Video, &meta(Some(3600), 0, 0, false, true)),
        0
    );
}

#[test]
fn video_quality_evaluation_is_pinned() {
    // Full feature: direct + >=40min + >=500MB + HD + subtitled -> capped at 1.0.
    let full = evaluate_video_quality(
        DocKind::Video,
        "SSNI-888 中文字幕 1080p",
        "",
        &meta(Some(3600), 1500, 1080, true, true),
    );
    assert!((full.quality_score - 1.0).abs() < 1e-9);
    assert!(!full.is_bait_clip);
    assert!(!full.is_short_preview);

    // Long-form without direct media: 0.35 (>=900) + 0.08 (>=120MB) + 0.13 (HD) = 0.56.
    let long = evaluate_video_quality(
        DocKind::Video,
        "普通长片",
        "",
        &meta(Some(900), 120, 1080, false, false),
    );
    assert!((long.quality_score - 0.56).abs() < 1e-9);
    assert!(!long.is_bait_clip);

    // 30s VIP-bait clip: flagged as bait + short preview, score 0.
    let bait = evaluate_video_quality(
        DocKind::Video,
        "看完整版点这里",
        "",
        &meta(Some(30), 10, 720, false, false),
    );
    assert!(bait.is_bait_clip);
    assert!(bait.is_short_preview);
    assert_eq!(bait.quality_score, 0.0);

    // Non-video post carrying VIP-bait wording without direct media is also flagged.
    let bait_post = evaluate_video_quality(
        DocKind::Post,
        "点此看完整",
        "",
        &meta(None, 0, 0, false, false),
    );
    assert!(bait_post.is_bait_clip);
    assert_eq!(bait_post.quality_score, 0.0);
    assert!(!bait_post.is_short_preview);
}

#[test]
fn nsfw_inference_is_pinned() {
    assert!(infer_nsfw_content("", &["SSNI-888".to_string()]));
    assert!(infer_nsfw_content("R18动漫", &[]));
    assert!(infer_nsfw_content("麻豆传媒国产AV首发", &[]));
    assert!(!infer_nsfw_content("每日新闻速递 国内外时事", &[]));
    assert!(!infer_nsfw_content("机场VPN使用教程 Clash 配置", &[]));
}

#[test]
fn safety_sentinel_query_and_text_gates_are_pinned() {
    assert!(SafetySentinel::check_text("出售幼女视频 私聊").is_err());
    assert!(SafetySentinel::check_text("本频道只分享电影资源，严禁儿童色情，违者封禁").is_ok());
    assert!(SafetySentinel::check_text("我家孩子今年15岁，上初三了，求推荐补习班").is_ok());
    assert!(SafetySentinel::check_text("中国 20岁 163cm 45kg 上门 过夜").is_ok());
    assert!(SafetySentinel::check_query("幼女").is_err());
    assert!(SafetySentinel::check_query("中文字幕 电影").is_ok());
}