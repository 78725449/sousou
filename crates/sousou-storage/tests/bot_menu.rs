use chrono::Utc;
use serde_json::json;
use sousou_core::*;
use sousou_storage::MemoryStorage;

#[tokio::test]
async fn bot_menu_draft_publish_rollback_is_versioned() {
    let store = MemoryStorage::new();
    let draft = json!({"schema_version":3,"nodes":[],"actions":{},"pages":{}});
    let saved = store.save_bot_menu_draft("@Main_Bot", &draft, Some(7)).await.unwrap();
    assert_eq!(saved.bot_username, "main_bot");
    assert_eq!(saved.published_revision_no, None);

    let v1 = json!({"schema_version":3,"nodes":[{"label":"v1"}],"actions":{},"pages":{}});
    let r1 = store.publish_bot_menu("main_bot", &v1, Some(7), "first").await.unwrap();
    assert_eq!(r1.version_no, 1);
    let current = store.get_bot_menu("MAIN_BOT").await.unwrap().unwrap();
    assert_eq!(current.published_revision_no, Some(1));
    assert_eq!(current.published_doc.as_ref().unwrap()["nodes"][0]["label"], "v1");

    let v2 = json!({"schema_version":3,"nodes":[{"label":"v2"}],"actions":{},"pages":{}});
    let r2 = store.publish_bot_menu("main_bot", &v2, Some(7), "second").await.unwrap();
    assert_eq!(r2.version_no, 2);
    let r3 = store.rollback_bot_menu("main_bot", 1, Some(7), "rollback").await.unwrap();
    assert_eq!(r3.version_no, 3);
    assert_eq!(r3.doc["nodes"][0]["label"], "v1");
    let revisions = store.list_bot_menu_revisions("main_bot").await.unwrap();
    assert_eq!(revisions.len(), 3);
    assert_eq!(revisions[0].version_no, 3);
}

#[tokio::test]
async fn parent_bot_and_system_bot_directory_are_explicit() {
    let store = MemoryStorage::new();
    let now = Utc::now();
    let make = |name: &str, owner: Option<i64>, parent: Option<&str>| BotInstance {
        bot_username: name.into(), bot_id: Some(1), owner_tg_uid: owner,
        bot_name: name.into(), token_cipher: "v1:x".into(), token_masked: "1:***".into(),
        profile_mode: BotProfileMode::FullAccess, companion_bot_username: None,
        parent_bot_username: parent.map(str::to_string), is_active: true,
        profile_aligned: true, profile_drift: vec![], revenue_enabled: true,
        last_profile_check_at: None, last_seen_at: None, total_queries: 0,
        created_at: now, updated_at: now,
    };
    store.upsert_bot_instance(&make("sys_main", None, None)).await.unwrap();
    store.upsert_bot_instance(&make("clone_one", Some(42), None)).await.unwrap();
    assert!(store.set_bot_parent("clone_one", Some("@sys_main")).await.unwrap());
    let clone = store.get_bot_instance("clone_one").await.unwrap().unwrap();
    assert_eq!(clone.parent_bot_username.as_deref(), Some("sys_main"));
    let systems = store.list_system_bots().await.unwrap();
    assert_eq!(systems.len(), 1);
    assert_eq!(systems[0].bot_username, "sys_main");
}
