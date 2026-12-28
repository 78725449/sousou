//! Bot handler 测试（菜单、回调、预览、搜索等路由行为）。

use super::*;
use serde_json::json;
use crate::features::growth::{growth_flag, growth_state, set_growth_flag};
use crate::result_views::ranking::{ordered_ranking_defs, rank_item_sub};
use sousou_core::ids::{ButtonId, PageId};
use sousou_core::menu::contract::{ButtonBinding, ButtonDoc, MenuDoc, PageDoc};

async fn test_ctx() -> BotRuntimeContext {
    let storage = Arc::new(sousou_storage::MemoryStorage::new());
    let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
    BotRuntimeContext {
        endpoint: BotEndpointConfig {
            token: "t".into(), username: "test_bot".into(),
            profile_mode: BotProfileMode::FullAccess, companion_bot_username: None,
        },
        engine, group_prefixes: vec![], public_base_url: None, withdraw_min_cents: 0, payment: None,
        action_sessions: Arc::new(crate::actions::PendingActionSessions::new()),
        group_card_seen: Arc::new(dashmap::DashMap::new()), bot_id: 0,
        brand: crate::brand::Brand::default(), owner_tg_uid: None,
        env_bot_usernames: Vec::new(), pinned_menu_id: None, preview: false,
    }
}

/// 菜单 = 品牌：menu doc 现在挂在 `menus` 行的 draft/published 上，BOT 通过
/// `bot_menu_bindings` 绑定到菜单。测试夹具保证至少有一个菜单并把 test bot 绑上去。
async fn publish_menu_doc(ctx: &BotRuntimeContext, doc: &MenuDoc) {
    let v = serde_json::to_value(doc).unwrap();
    let menu = match ctx.engine.storage.list_menus().await.unwrap().into_iter().next() {
        Some(m) => m,
        None => ctx.engine.storage.create_menu("搜搜", "", "", None).await.unwrap(),
    };
    ctx.engine.storage.set_bot_menu_binding(&ctx.endpoint.username, Some(menu.id)).await.unwrap();
    ctx.engine.storage.save_menu_draft(menu.id, &v, None).await.unwrap();
    ctx.engine.storage.publish_menu(menu.id, &v, None, "test").await.unwrap();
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

#[tokio::test]
async fn start_hint_reads_menu_doc_and_ignores_legacy_setting() {
    let ctx = test_ctx().await;
    let mut doc = MenuDoc::default();
    doc.start_hint_text = "请输入 {品牌} 关键词".into();
    publish_menu_doc(&ctx, &doc).await;
    ctx.engine.storage.put_setting("bot_menu_start_hint", &serde_json::json!("旧提示")).await.unwrap();
    let hint = crate::menu::start_hint_text(&ctx).await;
    assert_eq!(hint, format!("请输入 {} 关键词", ctx.brand.name));
}

#[tokio::test]
async fn empty_storage_never_synthesizes_menu_pages() {
    let ctx = test_ctx().await;
    let effective = crate::menu::resolve_effective_menu(&ctx, crate::menu::MenuMode::Published).await;
    assert!(effective.doc.pages.is_empty());
    assert!(effective.doc.buttons.is_empty());
    assert_eq!(crate::menu::start_page_for(&ctx, 0).await.text(), "菜单尚未配置。");
}

#[tokio::test]
async fn manual_menu_page_renders_dynamic_variables_from_inserted_list() {
    let ctx = test_ctx().await;
    ctx.engine.storage.record_search_log(&SearchLogRecord { tg_user_id: None, source_group_id: None, bot_username: "test_bot", query: "星际穿越", category: "all", result_count: 1, latency_ms: 10, chat_type: "private" }).await.unwrap();
    let mut doc = MenuDoc::default();
    let page_id = PageId::new("cmd:bot:hotkeys");
    doc.pages.insert(page_id.clone(), PageDoc {
        title: "热搜".into(), body_template: "{热搜词列表}".into(),
        inserted_variables: vec!["热搜词列表".into()], enabled: true,
    });
    doc.buttons.push(ButtonDoc::new(
        ButtonId::new("btn:hot-words"), page_id.clone(), "关键词列表",
        ButtonBinding::Variable { variable_key: "热搜词列表".into(), template_key: "keyword_list".into() },
    ));
    publish_menu_doc(&ctx, &doc).await;
    let page = crate::menu::render_menu_page(&ctx, 0, "tester", page_id.as_str(), None).await.expect("menu page");
    assert!(page.text().contains("星际穿越"), "{}", page.text());
    assert!(!page.rows.is_empty());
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
