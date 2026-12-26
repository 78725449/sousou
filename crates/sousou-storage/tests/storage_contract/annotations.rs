use sousou_core::*;
use sousou_storage::MemoryStorage;
use std::sync::Arc;

#[tokio::test]
async fn annotations_upsert_supersedes_and_lists_active_sorted() {
    let storage = Arc::new(MemoryStorage::new());
    let a = Annotation::content("doc:1", "adult", true).with_evidence(serde_json::json!({"rule":"doc.is_nsfw"}));
    let b = Annotation::content("doc:1", "gambling", true).with_version("rules-v1");
    assert_eq!(storage.upsert_annotations(&[a.clone(), b.clone()]).await.unwrap(), 2);
    // 相同内容重复写入不产生新行
    assert_eq!(storage.upsert_annotations(&[a.clone(), b.clone()]).await.unwrap(), 0);
    // 人工覆盖：旧 active 变 superseded，新 active 生效
    let human = Annotation::new(SubjectType::Content, "doc:1", "adult", false, AnnotationSource::Human)
        .with_version("admin");
    assert_eq!(storage.upsert_annotations(&[human]).await.unwrap(), 1);
    let active = storage.list_annotations("content", "doc:1").await.unwrap();
    assert_eq!(active.iter().map(|x| x.key.as_str()).collect::<Vec<_>>(), vec!["adult", "gambling"]);
    let adult = active.iter().find(|x| x.key == "adult").unwrap();
    assert_eq!(adult.source, AnnotationSource::Human);
    assert_eq!(adult.value, AnnotationValue::Bool(false));
    // 规则重打（低优先级）不得覆盖人工 active
    let rule_again = Annotation::content("doc:1", "adult", true).with_version("rules-v2");
    assert_eq!(storage.upsert_annotations(&[rule_again]).await.unwrap(), 0);
    let active = storage.list_annotations("content", "doc:1").await.unwrap();
    let adult = active.iter().find(|x| x.key == "adult").unwrap();
    assert_eq!(adult.source, AnnotationSource::Human);
    assert_eq!(adult.value, AnnotationValue::Bool(false));
    // 硬红线不可被人工覆盖
    let red = Annotation::content("doc:1", "safety_redline", true).with_version("rules-v1");
    assert_eq!(storage.upsert_annotations(&[red]).await.unwrap(), 1);
    let human_red = Annotation::new(
        SubjectType::Content,
        "doc:1",
        "safety_redline",
        false,
        AnnotationSource::Human,
    );
    assert_eq!(storage.upsert_annotations(&[human_red]).await.unwrap(), 0);
    let active = storage.list_annotations("content", "doc:1").await.unwrap();
    let red = active.iter().find(|x| x.key == "safety_redline").unwrap();
    assert_eq!(red.source, AnnotationSource::Rule);
    assert_eq!(red.value, AnnotationValue::Bool(true));
    assert!(storage.list_annotations("content", "doc:2").await.unwrap().is_empty());
    let peer = Annotation::peer(-1001, "impersonation", true);
    assert_eq!(storage.upsert_annotations(&[peer]).await.unwrap(), 1);
    assert_eq!(storage.list_annotations("peer", "-1001").await.unwrap().len(), 1);
}