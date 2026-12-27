//! 0066 menu = brand：`menus` / `menu_revisions` / `bot_menu_bindings` 契约测试。
//!
//! MemoryStorage 恒跑；设置 TEST_DATABASE_URL / TEST_REDIS_URL 时同一套断言验证 PostgreSQL。
//! 覆盖：菜单 CRUD + id 顺序 + 品牌改名/重名/trim、draft→publish→publish→rollback
//! 的版本链路、revisions DESC、绑定的 set/get/list/解除、NotFound 分支、
//! `delete_bot_instance` 顺带清绑定。
//!
//! PG 上是共享真库：每个用例用唯一后缀（`uniq`）建品牌名 / BOT 名，查全量列表时
//! 只看本用例创建的 id / 用户名（不能断言全表长度）。

use chrono::Utc;
use serde_json::json;
use sousou_core::*;
use sousou_storage::MemoryStorage;

#[path = "backends.rs"]
mod backends;
use backends::backends;

fn is_not_found(e: &SousouError) -> bool {
    matches!(e, SousouError::NotFound(_))
}

fn is_duplicate_brand(e: &SousouError) -> bool {
    matches!(e, SousouError::Storage(m) if m.contains("duplicate brand_name"))
}

/// 每次调用返回一个进程内唯一后缀（纳秒 + 原子序），PG 真库上用例间/多次运行不撞名。
fn uniq(tag: &str) -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    static SEQ: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{tag}_{}_{seq}", nanos % 1_000_000_000)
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
    for (name, store) in backends().await {
        let brand_a = format!("搜搜_{}", uniq("a"));
        let brand_b = format!("第二个品牌_{}", uniq("b"));

        // 新建（brand_name 前后空白要 trim，通道/按钮同理）。
        let a = store
            .create_menu(&format!("  {brand_a}  "), " @sousou_cn ", " {品牌}发现 ", Some(7))
            .await
            .unwrap();
        assert_eq!(a.brand_name, brand_a, "[{name}] brand_name trim");
        assert_eq!(a.official_channel, "@sousou_cn", "[{name}] 频道 trim");
        assert_eq!(a.menu_button, "{品牌}发现", "[{name}] 按钮 trim");
        assert_eq!(a.draft_doc, serde_json::json!({}), "[{name}] 新菜单 draft 为空对象");
        assert_eq!(a.published_revision_id, None, "[{name}]");
        assert_eq!(a.published_revision_no, None, "[{name}]");
        assert_eq!(a.published_doc, None, "[{name}]");
        assert_eq!(a.updated_by, Some(7), "[{name}]");

        let b = store.create_menu(&brand_b, "", "", None).await.unwrap();
        assert_ne!(a.id, b.id, "[{name}]");
        assert_eq!(b.menu_button, "", "[{name}] 空菜单按钮存空串，显示时回退默认");

        // list_menus 按 id ASC（创建顺序一致；PG 是共享库，只看本用例的两条）。
        let menus = store.list_menus().await.unwrap();
        let pos_a = menus.iter().position(|m| m.id == a.id).expect("a in list");
        let pos_b = menus.iter().position(|m| m.id == b.id).expect("b in list");
        assert!(pos_a < pos_b, "[{name}] list_menus 按 id ASC");
        assert!(
            menus.windows(2).all(|w| w[0].id < w[1].id),
            "[{name}] list_menus 全局 id 升序"
        );

        // get_menu 命中 / 未命中。
        let got = store.get_menu(a.id).await.unwrap().unwrap();
        assert_eq!(got.brand_name, brand_a, "[{name}]");
        assert!(store.get_menu(9_999_999).await.unwrap().is_none(), "[{name}]");

        // create_menu 重名（含 trim 后重名）→ Storage("duplicate brand_name")。
        let dup = store
            .create_menu(&format!(" {brand_a} "), "", "", None)
            .await
            .unwrap_err();
        assert!(
            is_duplicate_brand(&dup),
            "[{name}] 重名应报 duplicate brand_name，实际 {dup:?}"
        );

        // 改品牌三字段。
        let new_brand_b = format!("改过的品牌_{}", uniq("c"));
        let renamed = store
            .update_menu_brand(b.id, &new_brand_b, "@new_channel", "点我", Some(9))
            .await
            .unwrap();
        assert_eq!(renamed.brand_name, new_brand_b, "[{name}]");
        assert_eq!(renamed.official_channel, "@new_channel", "[{name}]");
        assert_eq!(renamed.menu_button, "点我", "[{name}]");
        assert_eq!(renamed.updated_by, Some(9), "[{name}]");
        assert_eq!(
            store.get_menu(b.id).await.unwrap().unwrap().brand_name,
            new_brand_b,
            "[{name}] 改名落库"
        );

        // 改名撞到别的菜单 → 重名错误；改成自己原来的名字（排除自身）不算重名。
        let clash = store
            .update_menu_brand(b.id, &brand_a, "", "", None)
            .await
            .unwrap_err();
        assert!(
            is_duplicate_brand(&clash),
            "[{name}] 改名撞其它菜单应报重名，实际 {clash:?}"
        );
        let self_ok = store
            .update_menu_brand(b.id, &new_brand_b, "", "", None)
            .await
            .unwrap();
        assert_eq!(self_ok.brand_name, new_brand_b, "[{name}] 改回自己的名字不算重名");

        // 菜单不存在 → NotFound。
        let missing = store.update_menu_brand(9_999_999, "x", "", "", None).await.unwrap_err();
        assert!(
            is_not_found(&missing),
            "[{name}] 改不存在的菜单应 NotFound，实际 {missing:?}"
        );
    }
}

#[tokio::test]
async fn menu_draft_publish_rollback_is_versioned() {
    for (name, store) in backends().await {
        let brand = format!("搜搜_{}", uniq("p"));
        let menu = store.create_menu(&brand, "@sousou_cn", "{品牌}发现", Some(7)).await.unwrap();
        let menu_id = menu.id;

        // draft 落库。
        let draft = json!({"schema_version":3,"nodes":[],"actions":{},"pages":{}});
        let saved = store.save_menu_draft(menu_id, &draft, Some(7)).await.unwrap();
        assert_eq!(saved.draft_doc, draft, "[{name}] draft 落库");
        assert_eq!(saved.published_revision_no, None, "[{name}] 只存 draft 不影响已发布版本");

        // publish v1。
        let v1 = json!({"schema_version":3,"nodes":[{"label":"v1"}],"actions":{},"pages":{}});
        let r1 = store.publish_menu(menu_id, &v1, Some(7), "first").await.unwrap();
        assert_eq!(r1.version_no, 1, "[{name}]");
        assert_eq!(r1.menu_id, menu_id, "[{name}]");
        assert_eq!(r1.note, "first", "[{name}]");
        assert_eq!(r1.published_by, Some(7), "[{name}]");
        let cur = store.get_menu(menu_id).await.unwrap().unwrap();
        assert_eq!(cur.published_revision_id, Some(r1.id), "[{name}] 指针指向 v1 行");
        assert_eq!(cur.published_revision_no, Some(1), "[{name}]");
        assert_eq!(cur.draft_doc, v1, "[{name}] 发布同时把 draft_doc 同步成该版本");
        assert_eq!(cur.published_doc.as_ref().unwrap()["nodes"][0]["label"], "v1", "[{name}]");

        // publish v2。
        let v2 = json!({"schema_version":3,"nodes":[{"label":"v2"}],"actions":{},"pages":{}});
        let r2 = store.publish_menu(menu_id, &v2, Some(7), "second").await.unwrap();
        assert_eq!(r2.version_no, 2, "[{name}]");
        assert!(r2.id > r1.id, "[{name}] 版本 id 单调递增（同一 id 序列）");
        assert_eq!(
            store.get_menu(menu_id).await.unwrap().unwrap().published_revision_no,
            Some(2),
            "[{name}]"
        );

        // rollback 到 v1 → 追加 v3，doc 回到 v1，draft_doc 同步成 v1。
        let r3 = store.rollback_menu(menu_id, 1, Some(7), "rollback").await.unwrap();
        assert_eq!(r3.version_no, 3, "[{name}]");
        assert_eq!(r3.doc["nodes"][0]["label"], "v1", "[{name}]");
        let after = store.get_menu(menu_id).await.unwrap().unwrap();
        assert_eq!(after.published_revision_no, Some(3), "[{name}]");
        assert_eq!(after.draft_doc["nodes"][0]["label"], "v1", "[{name}] 回滚后 draft_doc == v1");
        assert_eq!(after.draft_doc, v1, "[{name}]");
        assert_eq!(after.published_doc.as_ref().unwrap(), &v1, "[{name}] published_doc 同步回滚");

        // note 为空时默认 "回滚到 v{version_no}"。
        let r4 = store.rollback_menu(menu_id, 2, Some(7), "").await.unwrap();
        assert_eq!(r4.version_no, 4, "[{name}]");
        assert_eq!(r4.note, "回滚到 v2", "[{name}]");
        assert_eq!(r4.doc["nodes"][0]["label"], "v2", "[{name}]");

        // list_menu_revisions 按 version_no DESC，共 4 条。
        let revisions = store.list_menu_revisions(menu_id).await.unwrap();
        assert_eq!(revisions.len(), 4, "[{name}]");
        assert_eq!(
            revisions.iter().map(|r| r.version_no).collect::<Vec<_>>(),
            vec![4, 3, 2, 1],
            "[{name}] revisions DESC"
        );
        assert!(revisions.iter().all(|r| r.menu_id == menu_id), "[{name}] 版本归属");

        // 另一个菜单看不到这些版本（版本按 menu_id 隔离）。
        let other = store.create_menu(&format!("另一个_{}", uniq("o")), "", "", None).await.unwrap();
        assert!(store.list_menu_revisions(other.id).await.unwrap().is_empty(), "[{name}]");
        let other_r1 = store.publish_menu(other.id, &v1, None, "first").await.unwrap();
        assert_eq!(other_r1.version_no, 1, "[{name}] version_no 在 menu 内独立递增");

        // 改名（update_menu_brand）不能把已发布的版本字段冲掉：两后端都返回完整 Menu。
        let renamed = store
            .update_menu_brand(menu_id, &format!("改名_{}", uniq("rn")), "@c2", "", None)
            .await
            .unwrap();
        assert_eq!(renamed.published_revision_no, Some(4), "[{name}] 改名后保留已发布版本号");
        assert_eq!(
            renamed.published_doc.as_ref().and_then(|d| d["nodes"][0]["label"].as_str()),
            Some("v2"),
            "[{name}] 改名后保留 published_doc"
        );
        assert_eq!(
            renamed.published_revision_id,
            store.get_menu(menu_id).await.unwrap().unwrap().published_revision_id,
            "[{name}] 改名后 published_revision_id 一致"
        );

        // 不存在的菜单 / 不存在的版本 → NotFound。
        let e = store.save_menu_draft(9_999_999, &draft, None).await.unwrap_err();
        assert!(is_not_found(&e), "[{name}] save_menu_draft 不存在菜单应 NotFound，实际 {e:?}");
        let e = store.publish_menu(9_999_999, &v1, None, "x").await.unwrap_err();
        assert!(is_not_found(&e), "[{name}] publish_menu 不存在菜单应 NotFound，实际 {e:?}");
        let e = store.rollback_menu(menu_id, 99, None, "x").await.unwrap_err();
        assert!(is_not_found(&e), "[{name}] rollback 不存在版本应 NotFound，实际 {e:?}");
    }
}

#[tokio::test]
async fn bot_menu_bindings_set_get_list_clear() {
    for (name, store) in backends().await {
        let suffix = uniq("bind");
        let main_bot = format!("main_{suffix}");
        let alpha_bot = format!("alpha_{suffix}");
        let ghost_bot = format!("ghost_{suffix}");
        let menu = store.create_menu(&format!("搜搜_{suffix}"), "@sousou_cn", "", Some(7)).await.unwrap();
        let other = store.create_menu(&format!("第二个_{suffix}"), "", "", None).await.unwrap();

        // 未绑定 → None。
        assert_eq!(store.get_bot_menu_binding(&main_bot).await.unwrap(), None, "[{name}]");

        // 绑定（username 归一：trim / 去 @ / 小写）。
        assert!(store.set_bot_menu_binding(&format!("@{main_bot}"), Some(menu.id)).await.unwrap());
        assert_eq!(store.get_bot_menu_binding(&main_bot).await.unwrap(), Some(menu.id), "[{name}]");
        assert_eq!(
            store.get_bot_menu_binding(&format!("  @{} ", main_bot.to_uppercase())).await.unwrap(),
            Some(menu.id),
            "[{name}] 大写/空白/@ 归一"
        );

        // 重绑 = upsert。
        assert!(store.set_bot_menu_binding(&main_bot, Some(other.id)).await.unwrap());
        assert_eq!(store.get_bot_menu_binding(&main_bot).await.unwrap(), Some(other.id), "[{name}]");

        // list_bot_menu_bindings 按 bot_username ASC，且包含本用例的两条。
        assert!(store.set_bot_menu_binding(&alpha_bot, Some(menu.id)).await.unwrap());
        let bindings = store.list_bot_menu_bindings().await.unwrap();
        assert!(bindings.windows(2).all(|w| w[0].0 < w[1].0), "[{name}] 绑定列表按 bot_username ASC");
        assert!(
            bindings.contains(&(alpha_bot.clone(), menu.id)),
            "[{name}] alpha 绑定可见，实际 {bindings:?}"
        );
        assert!(
            bindings.contains(&(main_bot.clone(), other.id)),
            "[{name}] main 绑定已 upsert 为 other"
        );

        // 绑不存在的菜单 → NotFound，且不写入绑定。
        let e = store.set_bot_menu_binding(&ghost_bot, Some(9_999_999)).await.unwrap_err();
        assert!(is_not_found(&e), "[{name}] 绑不存在菜单应 NotFound，实际 {e:?}");
        assert_eq!(store.get_bot_menu_binding(&ghost_bot).await.unwrap(), None, "[{name}]");

        // 解除绑定（None）→ true，绑定消失。
        assert!(store.set_bot_menu_binding(&main_bot, None).await.unwrap());
        assert_eq!(store.get_bot_menu_binding(&main_bot).await.unwrap(), None, "[{name}]");
        let bindings = store.list_bot_menu_bindings().await.unwrap();
        assert!(bindings.iter().all(|(u, _)| u != &main_bot), "[{name}] 解除后不在列表");
        assert!(bindings.contains(&(alpha_bot.clone(), menu.id)), "[{name}] 其它绑定不受影响");
        // 重复解除仍返回 true（幂等）。
        assert!(store.set_bot_menu_binding(&main_bot, None).await.unwrap(), "[{name}] 重复解除幂等");
    }
}

#[tokio::test]
async fn deleting_bot_instance_clears_menu_binding() {
    for (name, store) in backends().await {
        let suffix = uniq("del");
        let bot = format!("sys_main_{suffix}");
        let menu = store.create_menu(&format!("搜搜_{suffix}"), "@sousou_cn", "", Some(7)).await.unwrap();
        let now = Utc::now();
        store
            .upsert_bot_instance(&BotInstance {
                bot_username: bot.clone(),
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
        assert!(store.set_bot_menu_binding(&format!("@{bot}"), Some(menu.id)).await.unwrap());
        assert_eq!(store.get_bot_menu_binding(&bot).await.unwrap(), Some(menu.id), "[{name}]");

        assert!(store.delete_bot_instance(&format!("@{bot}")).await.unwrap(), "[{name}] 删除实例");
        assert_eq!(
            store.get_bot_menu_binding(&bot).await.unwrap(),
            None,
            "[{name}] 删除实例时同步清掉它的菜单绑定"
        );
        assert!(
            store.list_bot_menu_bindings().await.unwrap().iter().all(|(u, _)| u != &bot),
            "[{name}] 绑定表里也没有残留"
        );
        // 菜单本身还在（绑定与菜单生命周期解耦）。
        assert!(store.get_menu(menu.id).await.unwrap().is_some(), "[{name}] 菜单不受影响");
    }
}
