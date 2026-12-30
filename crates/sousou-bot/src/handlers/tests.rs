//! Bot handler 测试（菜单、回调、预览、搜索等路由行为）。

use super::*;
use serde_json::json;
use crate::features::growth::{growth_flag, growth_state, set_growth_flag};
use crate::result_views::ranking::{ordered_ranking_defs, rank_item_sub};

async fn test_ctx() -> BotRuntimeContext {
    let storage = Arc::new(sousou_storage::MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    BotRuntimeContext {
        endpoint: BotEndpointConfig {
            token: "t".into(), username: "test_bot".into(),
            profile_mode: BotProfileMode::FullAccess, companion_bot_username: None,
        },
        engine, group_prefixes: vec![], public_base_url: None, withdraw_min_cents: 0, payment: None,
        group_card_seen: Arc::new(dashmap::DashMap::new()), bot_id: 0,
        brand: crate::brand::Brand::default(), owner_tg_uid: None,
        env_bot_usernames: Vec::new(), pinned_menu_id: None, preview: false,
    }
}

#[tokio::test]
async fn growth_flags_round_trip_in_settings() {
    let ctx = test_ctx().await;
    assert!(!growth_flag(&ctx, 777, "self_recommend").await);
    assert!(set_growth_flag(&ctx, 777, "self_recommend", true).await);
    assert!(growth_flag(&ctx, 777, "self_recommend").await);
    assert_eq!(growth_state(&ctx, 777).await.get("self_recommend_interval_days").and_then(|v| v.as_i64()), Some(1));
    assert!(set_growth_flag(&ctx, 777, "mutual_push", true).await);
    assert!(growth_flag(&ctx, 777, "mutual_push").await);
    assert!(set_growth_flag(&ctx, 777, "self_recommend", false).await);
    assert!(!growth_flag(&ctx, 777, "self_recommend").await);
}

/// 预览/模拟请求夹具（`PreviewRequest` 的测试构造）。
fn preview_request(ctx: &BotRuntimeContext) -> PreviewRequest {
    PreviewRequest {
        engine: ctx.engine.clone(),
        payment: None,
        username: ctx.endpoint.username.clone(),
        public_base_url: None,
        uid: 0,
        display_name: "超级管理员".into(),
        mode: "published".into(),
        menu_id: None,
    }
}

#[tokio::test]
async fn simulator_search_callback_replays_state_from_s_callback() {
    let ctx = test_ctx().await;
    sousou_index::seed::seed_demo_ecosystem(&ctx.engine).await.unwrap();
    let page = simulate_bot_search_callback(
        preview_request(&ctx),
        "Web3 链上阿尔法",
        "s:previewqid:all:all:new::all:1",
    ).await.expect("preview search callback");
    assert!(page.text.contains("Web3 链上阿尔法"), "{}", page.text);
    let controls = page.rows.iter().find(|r| r.iter().any(|b| b.text.contains("过滤"))).expect("controls row");
    assert!(controls.iter().any(|b| b.text.contains("综合")));
}




#[test]
fn rank_item_sub_formats_peer_and_video() {
    let peer = json!({"username": "web3_alpha_cn", "member_count": 46800, "grade": "A"});
    assert_eq!(rank_item_sub(&peer, "channel"), "@web3_alpha_cn · 46800 人 · 评级 A");
    let video = json!({"source_peer_title": "蓝光原盘", "views": 68400});
    assert_eq!(rank_item_sub(&video, "video"), "来源 蓝光原盘 · 68400 次观看");
}

fn def(key: &str) -> RankingDef {
    RankingDef { key: key.into(), title: format!("{key}榜"), metric: "manual".into(), filter: json!({}), limit_n: 20, enabled: true }
}

#[test]
fn ordered_ranking_defs_follow_contract_order() {
    let defs = vec![def("video"), def("group"), def("channel"), def("newcomer"), def("most_active_group")];
    let keys: Vec<String> = ordered_ranking_defs(&defs).into_iter().map(|d| d.key).collect();
    assert_eq!(keys, vec!["newcomer", "channel", "group", "video"]);
}

#[test]
fn search_text_units_count_fullwidth_as_two() {
    assert_eq!(search_text_units("abc 123"), 7);
    assert_eq!(search_text_units("中文"), 4);
    assert_eq!(search_text_units("a中"), 3);
}

#[test]
fn command_args_handles_bot_suffix_and_arguments() {
    assert_eq!(command_head("/help@test_bot"), "/help");
    assert_eq!(command_args("/help", "/help"), Some(""));
    assert_eq!(command_args("/help@test_bot", "/help"), Some(""));
    assert_eq!(command_args("/start q_abc", "/start"), Some("q_abc"));
    assert_eq!(command_args("/helper", "/help"), None);
    assert_eq!(command_args("普通消息", "/help"), None);
}

#[test]
fn parses_group_search_commands_and_ignores_other_slash_commands() {
}

/// 2026-12-31：`/api/admin/menu-preview`（`preview_bot_command_step`）要显示编排
/// 改过的覆盖（`copy_override`）+ 展开 `{品牌}` —— 之前只看代码默认。
#[tokio::test]
async fn preview_command_step_applies_copy_override_and_brand_expand() {
    use sousou_core::flow::CopyOverride;
    let ctx = test_ctx().await;
    let storage = ctx.engine.storage.clone();
    storage
        .upsert_copy_override(&CopyOverride {
            menu_id: 7,
            target_kind: "step".into(),
            target_id: "help".into(),
            field: "prompt".into(),
            value: "【覆盖】{品牌} 帮助（编排改的）".into(),
        })
        .await
        .unwrap();
    storage
        .upsert_copy_override(&CopyOverride {
            menu_id: 7,
            target_kind: "command".into(),
            target_id: "help".into(),
            field: "description".into(),
            value: "覆盖描述".into(),
        })
        .await
        .unwrap();

    let mut req = preview_request(&ctx);
    req.menu_id = Some(7);
    let out = preview_bot_command_step(req, sousou_core::flow::EntryScope::Bot, "help", None).await;
    let crate::handlers::preview::MenuPreviewOutcome::Page { page } = out else {
        panic!("expected page outcome");
    };
    assert!(page.text.contains("【覆盖】"), "override applied: {}", page.text);
    assert!(!page.text.contains("{品牌}"), "brand placeholder expanded: {}", page.text);
    assert!(page.text.contains("搜搜"), "brand name expanded: {}", page.text);
}

/// 没有覆盖时：默认文案不变（但 `{品牌}` 已展开）。
#[tokio::test]
async fn preview_command_step_defaults_and_brand_expand() {
    let ctx = test_ctx().await;
    let mut req = preview_request(&ctx);
    req.menu_id = Some(999);
    let out = preview_bot_command_step(req, sousou_core::flow::EntryScope::Bot, "help", None).await;
    let crate::handlers::preview::MenuPreviewOutcome::Page { page } = out else {
        panic!("expected page outcome");
    };
    assert!(!page.text.is_empty());
    assert!(!page.text.contains("{品牌}"));
}
