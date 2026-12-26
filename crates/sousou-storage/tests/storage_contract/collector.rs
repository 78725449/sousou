//! D02：SubjectCollector 状态落点（F 后激活、权限门禁、按用户名 join 设置）。

use sousou_core::collector::activate_subject_collection;
use sousou_core::*;
use sousou_storage::MemoryStorage;
use std::sync::Arc;

type Store = Arc<dyn StorageRepository>;

fn settings(chat_id: i64, username: &str, admin: bool, state: &str) -> GroupSettings {
    GroupSettings {
        chat_id,
        chat_title: format!("群 {chat_id}"),
        chat_username: Some(username.to_string()),
        bot_is_admin: admin,
        collector_state: state.to_string(),
        ..Default::default()
    }
}

#[tokio::test]
async fn full_collection_activates_collector_only_when_bot_is_admin() {
    let store: Store = Arc::new(MemoryStorage::new());
    store
        .upsert_group_settings(&settings(-100701, "Collector_Test_Chan", true, "inactive"))
        .await
        .unwrap();
    store
        .upsert_group_settings(&settings(-100702, "no_admin_chan", false, "inactive"))
        .await
        .unwrap();

    // 用户名大小写 / @ 前缀都能命中同一主体。
    assert_eq!(
        store
            .find_group_settings_by_username("@collector_test_chan")
            .await
            .unwrap()
            .unwrap()
            .chat_id,
        -100701
    );

    assert!(activate_subject_collection(store.as_ref(), "Collector_Test_Chan").await);
    let saved = store.get_group_settings(-100701).await.unwrap().unwrap();
    assert_eq!(saved.collector_state, SubjectCollector::ACTIVE);
    assert!(saved.collector_verified_at.is_some());
    // 已激活：第二次不再重复写。
    assert!(!activate_subject_collection(store.as_ref(), "collector_test_chan").await);

    // Bot 不是管理员：不激活。
    assert!(!activate_subject_collection(store.as_ref(), "no_admin_chan").await);
    let saved = store.get_group_settings(-100702).await.unwrap().unwrap();
    assert_eq!(saved.collector_state, SubjectCollector::INACTIVE);
    assert!(saved.collector_verified_at.is_none());
}
