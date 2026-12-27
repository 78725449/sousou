//! 0066 menu = brand：`menus` / `menu_revisions` / `bot_menu_bindings` 契约测试。
//!
//! 只用 `MemoryStorage`（PG 后端的同一套语义在 `pg_contract_env` 里跑）。
//! 覆盖：菜单 CRUD + id 顺序 + 品牌改名/重名/trim、draft→publish→publish→rollback
//! 的版本链路、revisions DESC、绑定的 set/get/list/解除、NotFound 分支、
//! `delete_bot_instance` 顺带清绑定。

use chrono::Utc;
use serde_json::json;
use sousou_core::*;
use sousou_storage::MemoryStorage;

fn is_not_found(e: &SousouError) -> bool {
    matches!(e, SousouError::NotFound(_))
}

fn is_duplicate_brand(e: &SousouError) -> bool {
    matches!(e, SousouError::Storage(m) if m.contains("duplicate brand_name"))
}

/// 与本次改动无关的既有契约（父 BOT / 系统 BOT 目录），保留不动。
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

#[tokio::test]
async fn menu_create_list_and_brand_update() {
    let store = MemoryStorage::new();

    // 新建（brand_name 前后空白要 trim，通道/按钮同理）。
    let a = store
        .create_menu("  搜搜  ", "@sousou_cn", "{品牌}发现", Some(7))
        .await
        .unwrap();
    assert_eq!(a.brand_name, "搜搜");
    assert_eq!(a.official_channel, "@sousou_cn");
    assert_eq!(a.menu_button, "{品牌}发现");
    assert_eq!(a.draft_doc, serde_json::json!({}));
    assert_eq!(a.published_revision_id, None);
    assert_eq!(a.published_revision_no, None);
    assert_eq!(a.published_doc, None);
    assert_eq!(a.updated_by, Some(7));

    let b = store.create_menu("第二个品牌", "", "", None).await.unwrap();
    assert_ne!(a.id, b.id);

    // list_menus 按 id ASC（创建顺序）。
    let menus = store.list_menus().await.unwrap();
    assert_eq!(menus.len(), 2);
    assert_eq!(menus[0].brand_name, "搜搜");
    assert_eq!(menus[1].brand_name, "第二个品牌");
    assert!(menus[0].id < menus[1].id);
    assert_eq!(menus[1].menu_button, "", "空菜单按钮存空串，显示时回退默认");

    // get_menu 命中 / 未命中。
    let got = store.get_menu(a.id).await.unwrap().unwrap();
    assert_eq!(got.brand_name, "搜搜");
    assert!(store.get_menu(9_999_999).await.unwrap().is_none());

    // create_menu 重名（含 trim 后重名）→ Storage("duplicate brand_name")。
    let dup = store.create_menu(" 搜搜 ", "", "", None).await.unwrap_err();
    assert!(is_duplicate_brand(&dup), "重名应报 duplicate brand_name，实际 {dup:?}");

    // 改品牌三字段。
    let renamed = store
        .update_menu_brand(b.id, "改过的品牌", "@new_channel", "点我", Some(9))
        .await
        .unwrap();
    assert_eq!(renamed.brand_name, "改过的品牌");
    assert_eq!(renamed.official_channel, "@new_channel");
    assert_eq!(renamed.menu_button, "点我");
    assert_eq!(renamed.updated_by, Some(9));
    assert_eq!(store.get_menu(b.id).await.unwrap().unwrap().brand_name, "改过的品牌");

    // 改名撞到别的菜单 → 重名错误；改成自己原来的名字（排除自身）不算重名。
    let clash = store
        .update_menu_brand(b.id, "搜搜", "", "", None)
        .await
        .unwrap_err();
    assert!(is_duplicate_brand(&clash), "改名撞其它菜单应报重名，实际 {clash:?}");
    let self_ok = store
        .update_menu_brand(b.id, "改过的品牌", "", "", None)
        .await
        .unwrap();
    assert_eq!(self_ok.brand_name, "改过的品牌");

    // 菜单不存在 → NotFound。
    let missing = store.update_menu_brand(9_999_999, "x", "", "", None).await.unwrap_err();
    assert!(is_not_found(&missing), "改不存在的菜单应 NotFound，实际 {missing:?}");
}

#[tokio::test]
async fn menu_draft_publish_rollback_is_versioned() {
    let store = MemoryStorage::new();
    let menu = store.create_menu("搜搜", "@sousou_cn", "{品牌}发现", Some(7)).await.unwrap();
    let menu_id = menu.id;

    // draft 落库。
    let draft = json!({"schema_version":3,"nodes":[],"actions":{},"pages":{}});
    let saved = store.save_menu_draft(menu_id, &draft, Some(7)).await.unwrap();
    assert_eq!(saved.draft_doc, draft);
    assert_eq!(saved.published_revision_no, None, "只存 draft 不影响已发布版本");

    // publish v1。
    let v1 = json!({"schema_version":3,"nodes":[{"label":"v1"}],"actions":{},"pages":{}});
    let r1 = store.publish_menu(menu_id, &v1, Some(7), "first").await.unwrap();
    assert_eq!(r1.version_no, 1);
    assert_eq!(r1.menu_id, menu_id);
    assert_eq!(r1.note, "first");
    assert_eq!(r1.published_by, Some(7));
    let cur = store.get_menu(menu_id).await.unwrap().unwrap();
    assert_eq!(cur.published_revision_id, Some(r1.id));
    assert_eq!(cur.published_revision_no, Some(1));
    assert_eq!(cur.draft_doc, v1, "发布同时把 draft_doc 同步成该版本");
    assert_eq!(cur.published_doc.as_ref().unwrap()["nodes"][0]["label"], "v1");

    // publish v2。
    let v2 = json!({"schema_version":3,"nodes":[{"label":"v2"}],"actions":{},"pages":{}});
    let r2 = store.publish_menu(menu_id, &v2, Some(7), "second").await.unwrap();
    assert_eq!(r2.version_no, 2);
    assert!(r2.id > r1.id, "版本 id 单调递增（同一 id 序列）");
    assert_eq!(
        store.get_menu(menu_id).await.unwrap().unwrap().published_revision_no,
        Some(2)
    );

    // rollback 到 v1 → 追加 v3，doc 回到 v1，draft_doc 同步成 v1。
    let r3 = store.rollback_menu(menu_id, 1, Some(7), "rollback").await.unwrap();
    assert_eq!(r3.version_no, 3);
    assert_eq!(r3.doc["nodes"][0]["label"], "v1");
    let after = store.get_menu(menu_id).await.unwrap().unwrap();
    assert_eq!(after.published_revision_no, Some(3));
    assert_eq!(after.draft_doc["nodes"][0]["label"], "v1", "回滚后 draft_doc == v1");
    assert_eq!(after.draft_doc, v1);

    // note 为空时默认 "回滚到 v{version_no}"。
    let r4 = store.rollback_menu(menu_id, 2, Some(7), "").await.unwrap();
    assert_eq!(r4.version_no, 4);
    assert_eq!(r4.note, "回滚到 v2");
    assert_eq!(r4.doc["nodes"][0]["label"], "v2");

    // list_menu_revisions 按 version_no DESC，共 4 条。
    let revisions = store.list_menu_revisions(menu_id).await.unwrap();
    assert_eq!(revisions.len(), 4);
    assert_eq!(
        revisions.iter().map(|r| r.version_no).collect::<Vec<_>>(),
        vec![4, 3, 2, 1]
    );
    assert!(revisions.iter().all(|r| r.menu_id == menu_id));

    // 另一个菜单看不到这些版本（版本按 menu_id 隔离）。
    let other = store.create_menu("另一个", "", "", None).await.unwrap();
    assert!(store.list_menu_revisions(other.id).await.unwrap().is_empty());
    let other_r1 = store.publish_menu(other.id, &v1, None, "first").await.unwrap();
    assert_eq!(other_r1.version_no, 1, "version_no 在 menu 内独立递增");

    // 不存在的菜单 / 不存在的版本 → NotFound。
    let e = store.save_menu_draft(9_999_999, &draft, None).await.unwrap_err();
    assert!(is_not_found(&e), "save_menu_draft 对不存在菜单应 NotFound，实际 {e:?}");
    let e = store.publish_menu(9_999_999, &v1, None, "x").await.unwrap_err();
    assert!(is_not_found(&e), "publish_menu 对不存在菜单应 NotFound，实际 {e:?}");
    let e = store.rollback_menu(menu_id, 99, None, "x").await.unwrap_err();
    assert!(is_not_found(&e), "rollback 到不存在版本应 NotFound，实际 {e:?}");
}

#[tokio::test]
async fn bot_menu_bindings_set_get_list_clear() {
    let store = MemoryStorage::new();
    let menu = store.create_menu("搜搜", "@sousou_cn", "", Some(7)).await.unwrap();
    let other = store.create_menu("第二个", "", "", None).await.unwrap();

    // 未绑定 → None。
    assert_eq!(store.get_bot_menu_binding("main_bot").await.unwrap(), None);

    // 绑定（username 归一：trim / 去 @ / 小写）。
    assert!(store.set_bot_menu_binding("@Main_Bot", Some(menu.id)).await.unwrap());
    assert_eq!(store.get_bot_menu_binding("main_bot").await.unwrap(), Some(menu.id));
    assert_eq!(store.get_bot_menu_binding("  @MAIN_BOT ").await.unwrap(), Some(menu.id));

    // 重绑 = upsert。
    assert!(store.set_bot_menu_binding("main_bot", Some(other.id)).await.unwrap());
    assert_eq!(store.get_bot_menu_binding("main_bot").await.unwrap(), Some(other.id));

    // list_bot_menu_bindings 按 bot_username ASC。
    assert!(store.set_bot_menu_binding("alpha_bot", Some(menu.id)).await.unwrap());
    let bindings = store.list_bot_menu_bindings().await.unwrap();
    assert_eq!(
        bindings,
        vec![("alpha_bot".to_string(), menu.id), ("main_bot".to_string(), other.id)]
    );

    // 绑不存在的菜单 → NotFound，且不写入绑定。
    let e = store.set_bot_menu_binding("ghost_bot", Some(9_999_999)).await.unwrap_err();
    assert!(is_not_found(&e), "绑不存在菜单应 NotFound，实际 {e:?}");
    assert_eq!(store.get_bot_menu_binding("ghost_bot").await.unwrap(), None);

    // 解除绑定（None）→ true，绑定消失。
    assert!(store.set_bot_menu_binding("main_bot", None).await.unwrap());
    assert_eq!(store.get_bot_menu_binding("main_bot").await.unwrap(), None);
    assert_eq!(store.list_bot_menu_bindings().await.unwrap().len(), 1);
    // 重复解除仍返回 true（幂等）。
    assert!(store.set_bot_menu_binding("main_bot", None).await.unwrap());
}

#[tokio::test]
async fn deleting_bot_instance_clears_menu_binding() {
    let store = MemoryStorage::new();
    let menu = store.create_menu("搜搜", "@sousou_cn", "", Some(7)).await.unwrap();
    let now = Utc::now();
    store
        .upsert_bot_instance(&BotInstance {
            bot_username: "sys_main".into(),
            bot_id: Some(1),
            owner_tg_uid: None,
            bot_name: "搜搜".into(),
            token_cipher: "v1:x".into(),
            token_masked: "1:***".into(),
            profile_mode: BotProfileMode::FullAccess,
            companion_bot_username: None,
            parent_bot_username: None,
            is_active: true,
            profile_aligned: true,
            profile_drift: vec![],
            revenue_enabled: true,
            last_profile_check_at: None,
            last_seen_at: None,
            total_queries: 0,
            created_at: now,
            updated_at: now,
        })
        .await
        .unwrap();
    assert!(store.set_bot_menu_binding("@sys_main", Some(menu.id)).await.unwrap());
    assert_eq!(store.get_bot_menu_binding("sys_main").await.unwrap(), Some(menu.id));

    assert!(store.delete_bot_instance("@sys_main").await.unwrap());
    assert_eq!(
        store.get_bot_menu_binding("sys_main").await.unwrap(),
        None,
        "删除实例时同步清掉它的菜单绑定"
    );
    assert!(store.list_bot_menu_bindings().await.unwrap().is_empty());
    // 菜单本身还在（绑定与菜单生命周期解耦）。
    assert!(store.get_menu(menu.id).await.unwrap().is_some());
}
