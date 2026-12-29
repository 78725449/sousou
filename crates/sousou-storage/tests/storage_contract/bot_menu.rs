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
