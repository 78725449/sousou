use super::*;

/// PageView → Telegram 适配器出口（仅测试/无副作用预览使用；实时交付走 `page_parts_tracked`）。
#[cfg(test)]
fn page_parts(page: PageView) -> (String, InlineKeyboardMarkup) {
    match page.into_telegram() {
        Ok(parts) => parts,
        Err(err) => {
            warn!("page view rejected: {err}");
            (
                "页面暂时无法显示，请返回 /start 重试。".to_string(),
                InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()),
            )
        }
    }
}

#[cfg(test)]
mod withdraw_tests {
    use super::withdrawal_chain_for_address;

    #[test]
    fn detects_payout_chains() {
        assert_eq!(withdrawal_chain_for_address("TXYZopYRdj2D9XRtbG411XZZ3kM5VkAeBf"), Some("TRC20"));
        assert_eq!(withdrawal_chain_for_address("EQD4FPq-PRDieyQKkizFTRtSDyucUIqrj0v_zXJmqaDp6_0t"), Some("TON"));
        assert_eq!(
            withdrawal_chain_for_address("0:83dfd552e63729b472fcbcc8c45ebcc6691702558b68ec7527e1ba403a0f31a8"),
            Some("TON")
        );
        assert_eq!(withdrawal_chain_for_address("0xabc"), None);
        assert_eq!(withdrawal_chain_for_address("TOOSHORT"), None);
    }
}

#[cfg(test)]
mod recharge_tests {
    use super::parse_recharge_amount;

    #[test]
    fn parses_custom_recharge_amounts() {
        assert_eq!(parse_recharge_amount("12.5"), Some(1250));
        assert_eq!(parse_recharge_amount("$20"), Some(2000));
        assert_eq!(parse_recharge_amount("20 USDT"), Some(2000));
        assert_eq!(parse_recharge_amount("20usdt"), Some(2000));
        assert_eq!(parse_recharge_amount("1,000.5"), Some(100050));
        assert_eq!(parse_recharge_amount("0"), None);
        assert_eq!(parse_recharge_amount("-5"), None);
        assert_eq!(parse_recharge_amount("abc"), None);
    }
}

#[cfg(test)]
mod hot_page_tests {
    use super::*;
    use crate::menu::surface_bot::SurfaceAdapter;
    use sousou_index::SearchEngine;
    use sousou_storage::MemoryStorage;
    use std::sync::Arc;

    async fn test_ctx() -> BotRuntimeContext {
        let storage = Arc::new(MemoryStorage::new());
        let engine = SearchEngine::new_in_memory(storage.clone()).await.unwrap();
        for _ in 0..3 {
            storage
                .record_search_log(None, None, "test_bot", "星际穿越", "all", 1, 10, "private")
                .await
                .unwrap();
        }
        BotRuntimeContext {
            endpoint: BotEndpointConfig {
                token: "t".into(),
                username: "test_bot".into(),
                profile_mode: BotProfileMode::FullAccess,
                companion_bot_username: None,
            },
            engine,
            group_prefixes: vec![],
            public_base_url: None,
            withdraw_min_cents: 0,
            payment: None,
            inputs: Arc::new(PendingInputs::new()),
            group_card_seen: Arc::new(dashmap::DashMap::new()),
            bot_id: 0,
            brand: crate::brand::Brand::default(),
            owner_tg_uid: None,
            env_bot_usernames: Vec::new(),
            preview: false,
        }
    }

    fn tg(page: PageView) -> (String, InlineKeyboardMarkup) {
        page_parts(page)
    }

    async fn publish_menu_doc(ctx: &BotRuntimeContext, doc: &MenuDoc) {
        let v = serde_json::to_value(doc).unwrap();
        ctx.engine
            .storage
            .save_bot_menu_draft(&ctx.endpoint.username, &v, None)
            .await
            .unwrap();
        ctx.engine
            .storage
            .publish_bot_menu(&ctx.endpoint.username, &v, None, "test")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn me_chain_pages_render_with_buttons() {
        let ctx = test_ctx().await;
        // 静态导航键盘已迁入菜单树：渲染器只产出动态按钮行
        let (overview, kb) = tg(render_me_overview(&ctx, 42, "测试用户").await);
        assert!(overview.contains("我的"));
        assert!(kb.inline_keyboard.is_empty(), "overview static keyboard must be tree-driven");

        let (marketing, mkb) = tg(render_me_marketing(&ctx, 42).await);
        assert!(marketing.contains("营销余额"));
        assert!(mkb.inline_keyboard.is_empty(), "marketing static keyboard must be tree-driven");

        let (recharge, kb) = tg(render_me_recharge("a:me.overview"));
        assert!(recharge.contains("请选择存款方式"));
        assert!(kb.inline_keyboard.is_empty(), "recharge static keyboard must be tree-driven");

        let (usdt, kb) = tg(render_me_usdt(&ctx));
        assert!(usdt.contains("未配置在线支付") || usdt.contains("USDT"));
        assert!(kb.inline_keyboard.is_empty(), "no payment configured => no amount buttons");

        let (invite, kb) = tg(render_me_invite(&ctx, 42, "a:me.overview").await);
        assert!(invite.contains("start=t") && !invite.contains("start=a_"), "{invite}");
        assert_eq!(kb.inline_keyboard.len(), 1, "invite keeps only dynamic share row");
        assert!(kb.inline_keyboard.iter().any(|row| row.iter().any(|b| b.text.contains("电报分享"))));

        let (growth, kb) = tg(render_me_growth(&ctx, 42).await);
        assert!(growth.contains("搜搜增长台"));
        assert!(growth.contains("经营诊断"));
        assert_eq!(kb.inline_keyboard.len(), 1, "growth keeps only dynamic autoself row");

        let (report, kb) = tg(render_me_report(&ctx, 42).await);
        assert!(report.contains("增长报表"));
        assert_eq!(kb.inline_keyboard.len(), 1, "report keeps only weekly toggle row");
        assert!(kb.inline_keyboard.iter().any(|row| row.iter().any(|b| b.text == "🔕 关闭群周报")));

        let (recall, _) = tg(render_me_recall(&ctx, 42).await);
        assert!(recall.contains("召回提醒"));

        let (assets, kb) = tg(render_me_assets(&ctx, 42, "channel").await);
        assert!(assets.contains("频道管理"));
        assert_eq!(kb.inline_keyboard.len(), 1, "assets page renders its own add button");
        assert!(
            kb.inline_keyboard[0].iter().any(|b| b.text.contains("添加新频道")),
            "missing dynamic add-channel button"
        );
    }

    #[tokio::test]
    async fn growth_flags_round_trip_in_settings() {
        let ctx = test_ctx().await;
        assert!(!growth_flag(&ctx, 777, "self_recommend").await);
        assert!(set_growth_flag(&ctx, 777, "self_recommend", true).await);
        assert!(growth_flag(&ctx, 777, "self_recommend").await);
        assert_eq!(
            growth_state(&ctx, 777)
                .await
                .get("self_recommend_interval_days")
                .and_then(|v| v.as_i64()),
            Some(1)
        );
        assert!(set_growth_flag(&ctx, 777, "mutual_push", true).await);
        assert!(growth_flag(&ctx, 777, "mutual_push").await);
        assert!(set_growth_flag(&ctx, 777, "self_recommend", false).await);
        assert!(!growth_flag(&ctx, 777, "self_recommend").await);
    }

    #[tokio::test]
    async fn help_and_earn_pages_render_with_buttons() {
        let ctx = test_ctx().await;
        let (help, kb) = tg(render_help_home(&ctx).await);
        assert!(help.contains("使用帮助"));
        assert!(help.contains("@test_bot"));
        assert!(kb.inline_keyboard.is_empty(), "help static keyboard must be tree-driven");

        let (search, kb) = tg(render_help_search(&ctx).await);
        assert!(search.contains("怎么使用 搜搜 搜索"));
        assert_eq!(kb.inline_keyboard.len(), 1, "help_search keeps dynamic example search row");
        assert!(kb.inline_keyboard[0].iter().any(|b| b.text.contains("搜「电影」")));
        let (index, kb) = tg(render_help_index(&ctx));
        assert!(index.contains("怎么收录群组或频道"));
        assert!(kb.inline_keyboard.is_empty());
        let (cmds, kb) = tg(render_help_commands(&ctx));
        assert!(cmds.contains("/config"));
        assert!(kb.inline_keyboard.is_empty());

        let (earn, ekb) = tg(render_earn_home(&ctx, 42).await);
        assert!(earn.contains("一起赚奖励"));
        assert!(ekb.inline_keyboard.is_empty(), "earn share entry comes from menu tree child node");

        let (badge, kb) = tg(render_earn_badge(&ctx));
        assert!(badge.contains("昵称新手推广奖励"));
        assert_eq!(kb.inline_keyboard.len(), 1, "badge keeps only claim row");
        let (bio, kb) = tg(render_earn_bio(&ctx));
        assert!(bio.contains("个人简介推广奖励"));
        assert_eq!(kb.inline_keyboard.len(), 1, "bio keeps only claim row");
    }

    #[tokio::test]
    async fn hot_page_has_five_window_buttons_and_defaults_to_three_days() {
        let ctx = test_ctx().await;
        let (text, kb) = page_parts(render_hot_page(&ctx, HotWindow::DEFAULT).await);
        assert!(text.contains("热搜榜 · 近三天"), "{text}");
        assert!(text.contains("星际穿越"), "{text}");
        let row0 = &kb.inline_keyboard[0];
        assert_eq!(row0.len(), 5);
        let labels: Vec<&str> = row0.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["今天", "近三天✓", "近七天", "近一月", "近三月"]);
        assert_eq!(
            row0[1].kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData("a:hot.window:3d".into())
        );
        // keyword deep-link button + back button are present
        assert!(kb
            .inline_keyboard
            .iter()
            .any(|row| row.iter().any(|b| b.text.contains("星际穿越"))));
        assert!(kb
            .inline_keyboard
            .last()
            .unwrap()
            .iter()
            .any(|b| b.text == "🔙 返回菜单"));
    }

    #[tokio::test]
    async fn discover_page_lists_category_buttons_three_per_row() {
        let ctx = test_ctx().await;
        let (text, kb) = tg(render_discover_categories(&ctx, 42, 0).await);
        assert!(text.contains("发现更多"), "{text}");
        assert!(text.contains("选择你感兴趣的类别"), "{text}");
        assert!(text.contains("星际穿越"), "top recommendation is clickable: {text}");
        assert!(text.contains("start=t"), "recommendation uses traffic token deep link: {text}");
        assert_eq!(kb.inline_keyboard.len(), 11); // refresh + 27 / 3 = 9 rows + back
        let first: Vec<&str> = kb.inline_keyboard[1]
            .iter()
            .map(|b| b.text.as_str())
            .collect();
        assert_eq!(first, vec!["🔍 同城交友", "🔞 成人内容", "🧩 兴趣社区"]);
        assert_eq!(
            kb.inline_keyboard[1][0].kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData("a:discover.categories:0".into())
        );
        let refresh = &kb.inline_keyboard[0][0];
        assert_eq!(refresh.text, "🔄 换一批");
        assert_eq!(
            refresh.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData("a:discover.categories:r:1".into())
        );
        assert!(kb
            .inline_keyboard
            .last()
            .unwrap()
            .iter()
            .any(|b| b.text == "🔙 返回"));
    }

    #[tokio::test]
    async fn discover_page_has_no_feedback_buttons_and_records_entity_impressions() {
        let ctx = test_ctx().await;
        ctx.engine
            .storage
            .save_ranking_snapshot(
                "channel",
                &serde_json::json!([
                    {"peer_id": -1001, "title": "测试频道", "username": "testchan", "tier": "d", "score": 9.0}
                ]),
            )
            .await
            .unwrap();
        let (text, kb) = tg(render_discover_categories(&ctx, 42, 0).await);
        assert!(text.contains("测试频道"), "{text}");
        let feedback = kb.inline_keyboard.iter().flatten().any(|b| {
            matches!(
                &b.kind,
                teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                    if d.starts_with("a:discover.feedback")
            )
        });
        assert!(!feedback, "discover page must no longer expose feedback buttons");
        // 曝光回写：本次展示的实体逐条写入统一 traffic_events。
        let events = ctx
            .engine
            .storage
            .list_user_traffic_events(42, None, 50)
            .await
            .unwrap();
        assert!(
            events.iter().any(|e| {
                e.event_type == TRAFFIC_EVENT_IMPRESSION
                    && e.surface == "bot_discovery"
                    && e.target_kind == "peer"
                    && e.target_ref == "-1001"
            }),
            "entity impression event missing: {events:?}"
        );
    }

    #[tokio::test]
    async fn discover_category_shows_only_actual_hit_keywords_sorted_by_count() {
        let ctx = test_ctx().await;
        let cat = ctx.engine.storage.list_hot_categories().await.unwrap()[0].clone();
        for (kw, times) in [("同城交友", 1), ("同城群", 3), ("附近交友", 5)] {
            for _ in 0..times {
                ctx.engine
                    .storage
                    .record_search_log(None, None, "test_bot", kw, "all", 1, 10, "private")
                    .await
                    .unwrap();
            }
            ctx.engine
                .storage
                .upsert_hot_keyword_meta(&HotKeywordMeta {
                    keyword: kw.to_string(),
                    category_id: Some(cat.id),
                    enabled: true,
                    sort: 0,
                })
                .await
                .unwrap();
        }
        let (text, kb) = tg(render_discover_keywords(&ctx, 42, Some(0)).await);
        assert!(text.contains("按触发次数排序的命中关键词"), "{text}");
        assert!(text.contains("同城交友"), "{text}");
        let first: Vec<&str> = kb.inline_keyboard[0]
            .iter()
            .map(|b| b.text.as_str())
            .collect();
        assert_eq!(first, vec!["附近交友", "同城群", "同城交友"]);
        // 关键词按钮是统一 traffic token 深链，点它才真正搜索。
        match &kb.inline_keyboard[0][0].kind {
            teloxide::types::InlineKeyboardButtonKind::Url(url) => {
                assert!(url.as_str().contains("start=t"), "{url}");
            }
            other => panic!("expected url button, got {other:?}"),
        }
        let last = kb.inline_keyboard.last().unwrap();
        assert_eq!(last.len(), 1);
        assert_eq!(last[0].text, "🔙 返回");

        // 没有实际命中记录的分类不展示分类种子词表兜底。
        let (empty_text, empty_kb) = tg(render_discover_keywords(&ctx, 42, Some(1)).await);
        assert!(empty_text.contains("该分类暂无命中关键词"), "{empty_text}");
        assert_eq!(empty_kb.inline_keyboard.len(), 1);
        assert_eq!(empty_kb.inline_keyboard[0][0].text, "🔙 返回");
    }

    #[tokio::test]
    async fn discover_page_has_no_builtin_fallback_when_categories_are_deleted() {
        let ctx = test_ctx().await;
        for c in ctx.engine.storage.list_hot_categories().await.unwrap() {
            ctx.engine.storage.delete_hot_category(&c.slug).await.unwrap();
        }
        let (text, kb) = tg(render_discover_categories(&ctx, 42, 0).await);
        assert!(text.contains("暂无分类"), "{text}");
        assert_eq!(kb.inline_keyboard.len(), 2); // refresh + back
        assert_eq!(kb.inline_keyboard[0][0].text, "🔄 换一批");
        assert_eq!(kb.inline_keyboard[1][0].text, "🔙 返回");
    }

    #[tokio::test]
    async fn managed_hot_words_are_merged_and_disabled_words_dropped() {
        let ctx = test_ctx().await;
        ctx.engine
            .storage
            .upsert_hot_keyword_meta(&HotKeywordMeta {
                keyword: "运营热词".to_string(),
                category_id: None,
                enabled: true,
                sort: 10,
            })
            .await
            .unwrap();
        ctx.engine
            .storage
            .upsert_hot_keyword_meta(&HotKeywordMeta {
                keyword: "隐藏热词".to_string(),
                category_id: None,
                enabled: false,
                sort: 20,
            })
            .await
            .unwrap();
        let (text, _) = tg(render_hot_page(&ctx, HotWindow::ThreeDays).await);
        assert!(text.contains("运营热词"), "{text}");
        assert!(!text.contains("隐藏热词"), "{text}");
        let first = text.lines().find(|l| l.starts_with("1.")).unwrap_or("");
        assert!(first.contains("运营热词"), "{first}");
    }

    #[tokio::test]
    async fn hot_page_yesterday_window_is_empty_for_fresh_searches() {
        let ctx = test_ctx().await;
        let (text, _) = tg(render_hot_page(&ctx, HotWindow::Yesterday).await);
        assert!(text.contains("热搜榜 · 昨天"), "{text}");
        assert!(!text.contains("星际穿越"), "{text}");
    }

    #[tokio::test]
    async fn simulator_search_callback_replays_state_from_s_callback() {
        let ctx = test_ctx().await;
        sousou_index::seed::seed_demo_ecosystem(&ctx.engine).await.unwrap();
        let page = simulate_bot_search_callback(
            ctx.engine.clone(),
            None,
            "test_bot",
            None,
            0,
            "Web3 链上阿尔法",
            "s:previewqid:all:all:new::all:1",
        )
        .await
        .expect("preview search callback");
        assert!(page.text.contains("Web3 链上阿尔法"), "{}", page.text);
        let controls = page
            .rows
            .iter()
            .find(|r| r.iter().any(|b| b.text.contains("过滤")))
            .expect("controls row");
        let labels: Vec<&str> = controls.iter().map(|b| b.text.as_str()).collect();
        assert!(labels.iter().any(|l| l.contains("综合")), "{labels:?}");
        assert!(labels.iter().any(|l| l.contains("返回首页")), "{labels:?}");
    }

    #[tokio::test]
    async fn rank_overview_renders_four_tabs_in_one_row_and_defaults_to_newcomer() {
        let ctx = test_ctx().await;
        let page = render_rank_overview(&ctx).await;
        let text = page.body.clone();

        // 四榜 tab 必须同一行，且默认选中新秀榜。
        let tabs = &page.rows[0];
        assert_eq!(tabs.len(), 4, "four board tabs share one row");
        let labels: Vec<&str> = tabs.iter().map(|b| b.text.as_str()).collect();
        assert!(labels[0].contains("新秀榜") && labels[0].starts_with('✓'), "{labels:?}");
        for name in ["频道榜", "群组榜", "内容榜"] {
            assert!(labels.iter().any(|l| l.contains(name)), "missing {name}: {labels:?}");
        }
        assert!(text.contains("⭐ 新秀榜"), "{text}");
        for board in ["newcomer", "channel", "group", "video"] {
            let expected = format!("a:ranking.board:{board}:all:rel:0:1");
            assert!(tabs.iter().any(|b| b.target == expected), "missing {expected}: {tabs:?}");
        }

        // 默认未选中内容榜：不出现内容子榜行；控制行只有 最新 · 过滤 · 返回首页（无下一页）。
        assert_eq!(page.rows.len(), 2, "tabs + controls only (no data, no next page)");
        let controls = page.rows.last().unwrap();
        let labels: Vec<&str> = controls.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["🆕 最新", "🔞 过滤", "🏠 返回首页"], "{labels:?}");
        assert_eq!(controls[2].target, "a:nav.start");
        assert_eq!(controls[0].target, "a:ranking.board:newcomer:all:new:0:1");
    }

    #[tokio::test]
    async fn rank_content_board_loads_sub_row_and_switches_heading() {
        let ctx = test_ctx().await;
        let total = render_rank_board(&ctx, "video").await;
        assert!(total.body.contains("🎉 内容总榜"), "{}", total.body);
        // 内容子榜行向上展开：位于四榜 tab 行上方。
        let subs = &total.rows[0];
        assert_eq!(subs.len(), 5, "video/photo/music/message/file row above tabs");
        let labels: Vec<&str> = subs.iter().map(|b| b.text.as_str()).collect();
        assert_eq!(labels, vec!["🎬 视频", "🖼️ 图片", "🎧 音乐", "💬 消息", "📁 文件"], "{labels:?}");
        assert!(subs.iter().any(|b| b.target == "a:ranking.board:video:photo:rel:0:1"));
        let tabs = &total.rows[1];
        assert_eq!(tabs.len(), 4);
        assert!(tabs[3].text.starts_with('✓'));
        assert!(tabs[3].text.contains("内容榜"));

        let photo = render_rank_board(&ctx, "video:photo:rel:0:1").await;
        assert!(photo.body.contains("🖼️ 图片榜"), "{}", photo.body);
        assert!(photo.rows[0].iter().any(|b| b.text.starts_with('✓') && b.text.contains("图片")));
        assert!(photo.rows[1].iter().any(|b| b.text.contains("内容榜") && b.text.starts_with('✓')));

        // 切换到其他榜单时不保留内容子榜行。
        let channel = render_rank_board(&ctx, "channel").await;
        assert_eq!(channel.rows.len(), 2, "channel board has no content sub row");
        assert!(channel.body.contains("📣 频道榜"), "{}", channel.body);
    }

    #[tokio::test]
    async fn rank_board_toggles_sort_filter_and_only_shows_next_when_more_pages() {
        let ctx = test_ctx().await;
        let items: Vec<serde_json::Value> = (0..12)
            .map(|i| {
                serde_json::json!({
                    "title": format!("条目{i}"),
                    "username": format!("peer_{i}"),
                    "member_count": 100 + i,
                    "grade": "E",
                    "is_nsfw": i == 0,
                    "activity_at": format!("2026-12-{:02}T00:00:00+00:00", i + 1),
                })
            })
            .collect();
        ctx.engine
            .storage
            .save_ranking_snapshot("newcomer", &serde_json::Value::Array(items))
            .await
            .unwrap();

        let first = render_rank_board(&ctx, "newcomer:all:rel:0:1").await;
        assert!(first.body.contains("第 1/2 页"), "{}", first.body);
        let controls: Vec<&str> = first.rows.last().unwrap().iter().map(|b| b.text.as_str()).collect();
        assert_eq!(controls, vec!["🆕 最新", "🔞 过滤", "下一页", "🏠 返回首页"], "{controls:?}");
        assert_eq!(first.rows.last().unwrap()[2].target, "a:ranking.board:newcomer:all:rel:0:2");

        let second = render_rank_board(&ctx, "newcomer:all:rel:0:2").await;
        assert!(second.body.contains("11. "), "{}", second.body);
        let controls: Vec<&str> = second.rows.last().unwrap().iter().map(|b| b.text.as_str()).collect();
        assert_eq!(controls, vec!["🆕 最新", "🔞 过滤", "🏠 返回首页"], "last page hides 下一页: {controls:?}");

        let latest = render_rank_board(&ctx, "newcomer:all:new:0:1").await;
        assert!(latest.body.contains("1. <b>条目11</b>"), "{}", latest.body);
        assert_eq!(latest.rows.last().unwrap()[0].text, "♻️ 综合");
        assert_eq!(latest.rows.last().unwrap()[0].target, "a:ranking.board:newcomer:all:rel:0:1");

        let filtered = render_rank_board(&ctx, "newcomer:all:rel:1:1").await;
        assert!(!filtered.body.contains("条目0"), "NSFW item filtered: {}", filtered.body);
        assert_eq!(filtered.rows.last().unwrap()[1].text, "🔄 过滤");
    }

    #[tokio::test]
    async fn default_menu_seed_uses_registry_actions_and_pages() {
        let _ctx = test_ctx().await;
        let doc = crate::menu::defaults::default_menu_doc();
        let report = lint_menu(&doc, &crate::menu::registry::registry_view());
        assert!(report.ok(), "default menu must pass lint: {report:?}");
        assert_eq!(doc.nodes.len(), 9);
        assert!(doc.actions.values().all(|a| a.verb == ActionVerb::OpenPage));
        assert!(crate::menu::registry::find_module("demo").is_some());
        let schema = crate::menu::registry::schema_json();
        assert!(schema["actions"].as_array().unwrap().len() >= 9);
        assert!(schema["modules"].as_array().unwrap().iter().any(|m| m["key"] == "demo"));
    }

    #[tokio::test]
    async fn default_root_menu_matches_soso_eight_entries_plus_clone_last_row() {
        let ctx = test_ctx().await;
        let page = start_page(&ctx).await;
        let doc = crate::menu::defaults::default_menu_doc();
        let expected: Vec<String> = doc.nodes.iter().map(|n| n.display_label()).collect();
        let labels: Vec<String> = page.rows.iter().flatten().map(|b| b.text.clone()).collect();
        assert_eq!(labels, expected);
        assert!(page.rows.iter().flatten().all(|b| b.node_key.is_some()));
        let root = preview_menu_root(
            ctx.engine.clone(), ctx.payment.clone(), &ctx.endpoint.username,
            None, 0, "admin",
        ).await;
        assert!(root.fixed_rows.is_empty());
        assert_eq!(root.rows.iter().map(|r| r.len()).collect::<Vec<_>>(), vec![2, 2, 2, 2, 1]);
        assert!(root.rows[0][0].node_key.is_some());
        let clone = doc.nodes.iter().find(|n| n.node_key == "rclone").unwrap();
        assert_eq!(clone.page_key, "root");
        assert_eq!(doc.node_action(clone).unwrap().module_key, "clone");
    }

    #[tokio::test]
    async fn cloned_bot_clone_entry_deep_links_to_main_bot_with_traffic_token() {
        let mut ctx = test_ctx().await;
        ctx.endpoint.username = "clone_bot".into();
        ctx.owner_tg_uid = Some(42);
        ctx.env_bot_usernames = vec!["main_bot".into()];
        let actor = ActorContext::new(
            Some(42),
            IdentitySource::TelegramMessage,
            0,
            "clone_bot",
            Some(42),
            ChatKind::Private,
            EntryKind::BotPrivate,
            "tester",
        );
        let page = start_page(&ctx).await;
        assert!(page.rows.iter().flatten().any(|b| b.text == "🤖 克隆机器人"));
        let (_, kb) = crate::render_frame::page_parts_tracked(
            &ctx,
            &actor,
            actor.entry_kind,
            &TrafficRef::default(),
            page,
        )
        .await;
        let button = kb
            .inline_keyboard
            .iter()
            .flatten()
            .find(|b| b.text == "🤖 克隆机器人")
            .expect("clone button present on cloned bot root menu");
        let teloxide::types::InlineKeyboardButtonKind::Url(url) = &button.kind else {
            panic!("cloned bot clone entry must be a URL deep link: {:?}", button.kind);
        };
        let link = url.as_str();
        assert!(link.starts_with("https://t.me/main_bot?start=t"), "{link}");
        let token = link.split("start=").nth(1).unwrap();
        let row = ctx.engine.storage.get_traffic_token(token).await.unwrap().unwrap();
        assert_eq!(row.purpose, "clone_bot");
        assert_eq!(row.target_ref, "main_bot");
        assert_eq!(row.creator_tg_uid, 42);
        assert_eq!(row.bot_username, "clone_bot");
    }

    #[tokio::test]
    async fn cloned_bot_clone_entry_is_hidden_when_no_system_bot_can_redirect() {
        let mut ctx = test_ctx().await;
        ctx.endpoint.username = "clone_bot".into();
        ctx.owner_tg_uid = Some(42);
        let actor = ActorContext::new(
            Some(42),
            IdentitySource::TelegramMessage,
            0,
            "clone_bot",
            Some(42),
            ChatKind::Private,
            EntryKind::BotPrivate,
            "tester",
        );
        let page = start_page(&ctx).await;
        let (_, kb) =
            crate::render_frame::page_parts_tracked(&ctx, &actor, actor.entry_kind, &TrafficRef::default(), page)
                .await;
        assert!(
            kb.inline_keyboard
                .iter()
                .flatten()
                .all(|b| b.text != "🤖 克隆机器人"),
            "unresolvable clone entry must not stay as a dead button"
        );
    }

    #[tokio::test]
    async fn clone_page_renders_as_module_page_and_is_blocked_on_cloned_bot() {
        let ctx = test_ctx().await;
        let module = crate::menu::registry::find_module("clone").expect("clone module");
        let cx = crate::menu::registry::ModuleContext {
            ctx: ctx.clone(), uid: 42, display_name: "tester".into(),
        };
        let plan = module.render_page(&cx, "clone.bot", &serde_json::Value::Null).await.expect("clone page");
        let page = crate::menu::surface_bot::BotSurfaceAdapter.render(&plan);
        let text = page_text(&page);
        assert!(text.contains("@BotFather"), "{text}");
        assert!(text.contains("@test_bot"), "{text}");
        let mut cloned = ctx.clone();
        cloned.owner_tg_uid = Some(42);
        let outcome = crate::menu::router::handle_action_key(
            &cloned, 42, "tester", "xclone", crate::menu::resolver::MenuMode::Published,
        ).await;
        assert!(matches!(outcome, crate::menu::router::MenuRouterOutcome::Toast(_)), "{outcome:?}");
    }

    #[tokio::test]
    async fn preview_menu_page_and_node_render_draft_registry_pages() {
        let ctx = test_ctx().await;
        let root = crate::menu::preview_root_page(&ctx, 42, crate::menu::resolver::MenuMode::Draft).await;
        assert!(root.rows.iter().flatten().any(|b| b.target == "a:xhot"));
        let page = crate::handlers::preview_bot_menu_page(
            ctx.engine.clone(), ctx.payment.clone(), &ctx.endpoint.username,
            None, 42, "tester", "draft", Some("rhot"), None,
        ).await.expect("hot node preview");
        assert!(!page.text.is_empty());
        assert!(!page.rows.is_empty());
        let module_page = crate::handlers::preview_bot_menu_page(
            ctx.engine.clone(), ctx.payment.clone(), &ctx.endpoint.username,
            None, 42, "tester", "draft", None, Some("discover"),
        ).await.expect("discover page preview");
        assert!(!module_page.text.is_empty());
    }

    #[tokio::test]
    async fn simulator_handles_commands_keywords_and_reply_buttons() {
        let ctx = test_ctx().await;
        let root = simulate_bot_message(
            ctx.engine.clone(), ctx.payment.clone(), "test_bot", None, 0, "测试用户", "/start",
        )
        .await
        .expect("/start preview");
        assert!(root.rows.iter().flatten().count() >= 8);
        let help = simulate_bot_message(
            ctx.engine.clone(), ctx.payment.clone(), "test_bot", None, 0, "测试用户", "/help",
        )
        .await
        .expect("/help preview");
        assert!(help.text.contains("帮助"), "{}", help.text);
        let mine = simulate_bot_message(
            ctx.engine.clone(), ctx.payment.clone(), "test_bot", None, 0, "测试用户", "👤 我的",
        )
        .await
        .expect("reply keyboard preview");
        assert!(mine.text.contains("我的"), "{}", mine.text);
        let keyword = simulate_bot_message(
            ctx.engine.clone(), ctx.payment.clone(), "test_bot", None, 0, "测试用户", "星际穿越",
        )
        .await
        .expect("keyword preview");
        assert!(!keyword.text.is_empty());
        assert_eq!(reply_keyboard_action("🏠 首页"), Some("nav.start"));
        assert_eq!(reply_keyboard_action("🧭 发现"), Some("discover.categories"));
        assert_eq!(reply_keyboard_action("随便输入"), None);
    }

    #[tokio::test]
    async fn default_menu_is_data_driven_and_supports_ranking_board_items() {
        let ctx = test_ctx().await;
        let mut doc = crate::menu::defaults::default_menu_doc();
        let mut node = PlacementNode::new("nchanrank", ROOT_PAGE_KEY, "ChannelRank");
        node.icon = "C".into();
        node.slot = 4;
        node.order = 20;
        node.action_key = Some("xchanrank".into());
        doc.nodes.push(node);
        doc.actions.insert(
            "xchanrank".into(),
            ActionRef::open_page("xchanrank", "ranking", "ranking.channel"),
        );
        let report = lint_menu(&doc, &crate::menu::registry::registry_view());
        assert!(report.ok(), "data-driven channel ranking entry must lint: {report:?}");
        publish_menu_doc(&ctx, &doc).await;
        let page = start_page(&ctx).await;
        let button = page.rows.iter().flatten().find(|b| b.text == "C ChannelRank").expect("channel ranking button");
        assert_eq!(button.target, "a:xchanrank");
        let outcome = crate::menu::router::handle_action_key(
            &ctx, 42, "tester", "xchanrank", crate::menu::resolver::MenuMode::Published,
        ).await;
        let crate::menu::router::MenuRouterOutcome::Render(plan) = outcome else {
            panic!("channel ranking should render: {outcome:?}");
        };
        assert!(!plan.full_text().is_empty());
    }

    fn page_text(page: &PageView) -> &str {
        page.text()
    }

    fn page_labels(page: &PageView) -> Vec<String> {
        page.rows.iter().flatten().map(|b| b.text.clone()).collect()
    }

    fn page_callback(page: &PageView, label: &str) -> Option<String> {
        page.rows
            .iter()
            .flatten()
            .find(|b| b.text == label)
            .map(|b| b.target.clone())
    }

    #[tokio::test]
    async fn menu_tree_renders_nested_internal_pages_and_nav_home() {
        let ctx = test_ctx().await;
        let mut doc = crate::menu::defaults::default_menu_doc();
        let me_pk = internal_page_key("rme");
        doc.ensure_page(&me_pk, "Me internal");
        if let Some(n) = doc.find_node_mut("rme") { n.action_key = None; }
        let mut sub = PlacementNode::new("ntest", &me_pk, "Custom submenu");
        sub.icon = "T".into();
        doc.nodes.push(sub);
        let child_pk = internal_page_key("ntest");
        doc.ensure_page(&child_pk, "Child page").body_template = "<b>Custom body</b>".into();
        let mut child = PlacementNode::new("nchild", &child_pk, "Child");
        child.icon = "C".into();
        child.action_key = Some("xnavback".into());
        doc.nodes.push(child);
        doc.actions.insert("xnavback".into(), ActionRef::nav("xnavback", ActionVerb::NavHome));
        let report = lint_menu(&doc, &crate::menu::registry::registry_view());
        assert!(report.ok(), "nested doc must lint: {report:?}");
        publish_menu_doc(&ctx, &doc).await;
        let root = start_page(&ctx).await;
        assert!(root.rows.iter().flatten().any(|b| b.target == "m:rme"));
        let outcome = crate::menu::router::handle_node(
            &ctx, 42, "tester", "rme", crate::menu::resolver::MenuMode::Published,
        ).await;
        let crate::menu::router::MenuRouterOutcome::Render(plan) = outcome else {
            panic!("container should render internal page: {outcome:?}");
        };
        let page = crate::menu::surface_bot::BotSurfaceAdapter.render(&plan);
        assert!(page_labels(&page).iter().any(|l| l == "T Custom submenu"));
        let outcome = crate::menu::router::handle_node(
            &ctx, 42, "tester", "ntest", crate::menu::resolver::MenuMode::Published,
        ).await;
        let crate::menu::router::MenuRouterOutcome::Render(plan) = outcome else {
            panic!("nested container should render internal page: {outcome:?}");
        };
        let page = crate::menu::surface_bot::BotSurfaceAdapter.render(&plan);
        assert!(page_text(&page).contains("Custom body"));
        assert!(page_labels(&page).iter().any(|l| l == "C Child"));
        assert_eq!(page_callback(&page, "C Child").as_deref(), Some("a:xnavback"));
    }

    #[tokio::test]
    async fn start_hint_reads_menu_doc_and_ignores_legacy_setting() {
        let ctx = test_ctx().await;
        let mut doc = crate::menu::defaults::default_menu_doc();
        doc.start_hint_text = "请输入 {品牌} 关键词".into();
        publish_menu_doc(&ctx, &doc).await;
        ctx.engine
            .storage
            .put_setting("bot_menu_start_hint", &serde_json::json!("旧提示"))
            .await
            .unwrap();
        let hint = crate::menu::start_hint_text(&ctx).await;
        assert_eq!(hint, format!("请输入 {} 关键词", ctx.brand.name));
    }

    #[tokio::test]
    async fn module_page_body_override_is_applied_and_marked_in_plan() {
        let ctx = test_ctx().await;
        let mut doc = crate::menu::defaults::default_menu_doc();
        doc.ensure_page("hot", "热搜榜").body_template = "自定义 {时间窗}\n{热搜词列表}".into();
        publish_menu_doc(&ctx, &doc).await;
        let outcome = crate::menu::router::handle_action_key(
            &ctx, 42, "tester", "xhot", crate::menu::resolver::MenuMode::Published,
        ).await;
        let crate::menu::router::MenuRouterOutcome::Render(plan) = outcome else {
            panic!("hot action should render: {outcome:?}");
        };
        assert!(plan.body.starts_with("自定义 "), "{}", plan.body);
        let meta = plan.body_template.expect("template meta preserved");
        assert_eq!(meta.key, "hot_keywords");
        assert!(meta.template.starts_with("自定义 "), "{}", meta.template);
    }

    #[tokio::test]
    async fn menu_action_keys_route_to_modules_and_refresh_when_disabled() {
        let ctx = test_ctx().await;
        let outcome = crate::menu::router::handle_action_key(
            &ctx, 42, "tester", "xhot", crate::menu::resolver::MenuMode::Published,
        ).await;
        let crate::menu::router::MenuRouterOutcome::Render(plan) = outcome else {
            panic!("hot action should open module page: {outcome:?}");
        };
        assert!(!plan.full_text().is_empty());
        let mut doc = crate::menu::defaults::default_menu_doc();
        doc.find_node_mut("rhot").unwrap().enabled = false;
        publish_menu_doc(&ctx, &doc).await;
        let outcome = crate::menu::router::handle_action_key(
            &ctx, 42, "tester", "xhot", crate::menu::resolver::MenuMode::Published,
        ).await;
        assert!(matches!(outcome, crate::menu::router::MenuRouterOutcome::RefreshRoot { .. }), "{outcome:?}");
    }

    #[tokio::test]
    async fn ads_center_renders_catalog_then_enabled_slots() {
        let ctx = test_ctx().await;
        let (root_text, root_kb) = tg(render_ads_center(&ctx, 42, "").await);
        assert!(root_text.contains("营销中心"), "{root_text}");
        let type_buttons = root_kb
            .inline_keyboard
            .iter()
            .flatten()
            .filter(|b| match &b.kind {
                teloxide::types::InlineKeyboardButtonKind::CallbackData(d) => {
                    d.starts_with("a:ads.center:") && d.matches(':').count() == 2
                }
                _ => false,
            })
            .count();
        assert_eq!(type_buttons, 6, "catalog renders exactly six ad kinds");

        let mut keyword_slot = ctx
            .engine
            .storage
            .list_ad_slots(true)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.kind == AD_KIND_KEYWORD_RANK)
            .unwrap();
        keyword_slot.enabled = true;
        ctx.engine.storage.upsert_ad_slot(&keyword_slot).await.unwrap();
        let (keyword_text, _) = tg(render_ads_center(&ctx, 42, AD_KIND_KEYWORD_RANK).await);
        assert!(keyword_text.contains("关键词排名广告"), "{keyword_text}");
        assert!(keyword_text.contains("/key 关键词"), "{keyword_text}");

        let mut slot = ctx
            .engine
            .storage
            .list_ad_slots(true)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.kind == AD_KIND_SEARCH_TOP_CAROUSEL)
            .unwrap();
        slot.enabled = true;
        slot.price_cents = 1234;
        let saved = ctx.engine.storage.upsert_ad_slot(&slot).await.unwrap();
        let (kind_text, kind_kb) = tg(render_ads_center(&ctx, 42, AD_KIND_SEARCH_TOP_CAROUSEL).await);
        assert!(kind_text.contains("搜索结果顶部轮播广告"), "{kind_text}");
        assert!(kind_kb.inline_keyboard.iter().flatten().any(|b| {
            b.text.contains("12.34 USDT")
                && matches!(
                    &b.kind,
                    teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                        if d == &format!("a:ads.center:buy:{}", saved.id)
                )
        }));
    }

    #[tokio::test]
    async fn ad_order_page_switches_between_recharge_and_pay_by_balance() {
        let ctx = test_ctx().await;
        let mut slot = ctx
            .engine
            .storage
            .list_ad_slots(true)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.kind == AD_KIND_SEARCH_TOP_CAROUSEL)
            .unwrap();
        slot.enabled = true;
        slot.price_cents = 300;
        slot.capacity = 2;
        let slot = ctx.engine.storage.upsert_ad_slot(&slot).await.unwrap();
        let draft = AdOrderDraft {
            slot_id: slot.id,
            request_key: "order-page-balance".into(),
            title: "余额感知订单".into(),
            target_url: "https://t.me/example".into(),
            keyword: "alpha".into(),
            ..Default::default()
        };
        let order = ctx.engine.storage.create_ad_order(42, &draft).await.unwrap();
        assert_eq!(order.status, AD_ORDER_PENDING_PAYMENT);

        let (poor_text, poor_kb) = tg(
            render_ad_order_page(&ctx, 42, order.id)
                .await
                .expect("order page"),
        );
        assert!(poor_text.contains("立即充值") || poor_text.contains("余额不足"), "{poor_text}");
        assert!(poor_kb.inline_keyboard.iter().flatten().any(|b| matches!(
            &b.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                if d == &format!("a:ads.center:recharge:{}", order.id)
        )));

        ctx.engine
            .storage
            .credit_ad_wallet(42, 300, "deposit:order-page", "recharge")
            .await
            .unwrap();
        let (rich_text, rich_kb) = tg(
            render_ad_order_page(&ctx, 42, order.id)
                .await
                .expect("order page"),
        );
        assert!(rich_text.contains("立即支付"), "{rich_text}");
        assert!(rich_kb.inline_keyboard.iter().flatten().any(|b| matches!(
            &b.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                if d == &format!("a:ads.center:pay:{}", order.id)
        )));

        let paid = ctx.engine.storage.pay_ad_order(order.id, 42).await.unwrap();
        assert_eq!(paid.status, AD_ORDER_PENDING_REVIEW);
        let (paid_text, _) = tg(
            render_ad_order_page(&ctx, 42, order.id)
                .await
                .expect("order page"),
        );
        assert!(paid_text.contains("待审核"), "{paid_text}");
        assert!(render_ad_order_page(&ctx, 43, order.id).await.is_none());
    }

    #[tokio::test]
    async fn keyword_rank_page_quote_and_reminder_flow() {
        let ctx = test_ctx().await;
        let mut slot = ctx
            .engine
            .storage
            .list_ad_slots(true)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.kind == AD_KIND_KEYWORD_RANK)
            .unwrap();
        slot.enabled = true;
        slot.price_cents = 1_000;
        slot.duration_days = 30;
        slot.rank_prices_cents = (1..=10).map(|n| n * 1_000).collect();
        let slot = ctx.engine.storage.upsert_ad_slot(&slot).await.unwrap();

        for _ in 0..2 {
            ctx.engine
                .storage
                .record_search_log(None, None, "test_bot", "Alpha", "all", 1, 10, "private")
                .await
                .unwrap();
        }
        let (text, kb) = tg(render_keyword_rank_page(&ctx, 42, "Alpha").await);
        assert!(text.contains("Alpha"), "{text}");
        assert!(text.contains("第2名 · 20.00 USDT/月"), "{text}");
        assert!(kb.inline_keyboard.iter().flatten().any(|b| matches!(
            &b.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                if d.starts_with("a:ads.keyword:buy:")
        )));

        let order = quote_keyword_rank_order(
            ctx.engine.storage.as_ref(),
            &slot,
            42,
            "Alpha",
            2,
            Utc::now(),
        )
        .await
        .unwrap();
        assert_eq!(order.price_cents, 2_000);
        assert!(order.quote_expires_at.is_some());
        let (quote_text, quote_kb) = tg(render_keyword_rank_quote(&ctx, 42, order.id).await);
        assert!(quote_text.contains("24小时"), "{quote_text}");
        assert!(quote_kb.inline_keyboard.iter().flatten().any(|b| {
            b.text.contains("确认支付")
                && matches!(
                    &b.kind,
                    teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                        if d == &format!("a:ads.center:order:{}", order.id)
                )
        }));

        let active_draft = AdOrderDraft {
            slot_id: slot.id,
            request_key: "kwrank:active".into(),
            title: "关键词排名".into(),
            target_url: "https://t.me/example".into(),
            keyword: "Alpha".into(),
            rank_position: Some(1),
            ..Default::default()
        };
        let active_order = ctx.engine.storage.create_ad_order(42, &active_draft).await.unwrap();
        ctx.engine
            .storage
            .credit_ad_wallet(42, 10_000, "dep:kwrank", "test")
            .await
            .unwrap();
        let paid = ctx.engine.storage.pay_ad_order(active_order.id, 42).await.unwrap();
        let active = ctx
            .engine
            .storage
            .review_ad_order(paid.id, true, "ok")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(active.status, AD_ORDER_ACTIVE);

        let (sold_text, sold_kb) = tg(render_keyword_rank_page(&ctx, 42, "Alpha").await);
        assert!(sold_text.contains("已售"), "{sold_text}");
        assert!(sold_kb
            .inline_keyboard
            .iter()
            .flatten()
            .any(|b| b.text.contains("到期提醒")));

        set_keyword_rank_reminder(ctx.engine.storage.as_ref(), 42, "Alpha", 1, true)
            .await
            .unwrap();
        let (remind_text, remind_kb) = tg(render_keyword_rank_reminder(&ctx, 42, "Alpha", 1, true).await);
        assert!(remind_text.contains("已订阅广告位到期提醒"), "{remind_text}");
        assert!(remind_kb
            .inline_keyboard
            .iter()
            .flatten()
            .any(|b| b.text == "取消到期提醒"));
    }

    #[tokio::test]
    async fn keyword_rank_paid_order_exposes_edit_creative_and_reuses_order_fields() {
        let ctx = test_ctx().await;
        let mut slot = ctx
            .engine
            .storage
            .list_ad_slots(true)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.kind == AD_KIND_KEYWORD_RANK)
            .unwrap();
        slot.enabled = true;
        slot.rank_prices_cents = (1..=10).map(|n| n * 1_000).collect();
        let slot = ctx.engine.storage.upsert_ad_slot(&slot).await.unwrap();
        ctx.engine
            .storage
            .credit_ad_wallet(42, 10_000, "dep:edit-creative", "test")
            .await
            .unwrap();
        let order = quote_keyword_rank_order(
            ctx.engine.storage.as_ref(),
            &slot,
            42,
            "创意测试词",
            1,
            Utc::now(),
        )
        .await
        .unwrap();
        let paid = ctx.engine.storage.pay_ad_order(order.id, 42).await.unwrap();
        assert_eq!(paid.status, AD_ORDER_PENDING_REVIEW);

        let (text, kb) = tg(
            render_ad_order_page(&ctx, 42, paid.id)
                .await
                .expect("order page"),
        );
        assert!(text.contains("编辑创意"), "{text}");
        assert!(kb.inline_keyboard.iter().flatten().any(|b| matches!(
            &b.kind,
            teloxide::types::InlineKeyboardButtonKind::CallbackData(d)
                if d == &format!("a:ads.center:creative:{}", paid.id)
        )));

        let edited = ctx
            .engine
            .storage
            .update_ad_order_creative(
                paid.id,
                42,
                "关键词排名广告",
                "https://t.me/keyword_rank_creative",
                "",
            )
            .await
            .unwrap()
            .unwrap();
        assert_eq!(edited.target_url, "https://t.me/keyword_rank_creative");
        let (edited_text, _) = tg(
            render_ad_order_page(&ctx, 42, paid.id)
                .await
                .expect("order page"),
        );
        assert!(edited_text.contains("https://t.me/keyword_rank_creative"), "{edited_text}");
        let active = ctx
            .engine
            .storage
            .review_ad_order(paid.id, true, "ok")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(active.status, AD_ORDER_ACTIVE);
    }

    #[test]
    fn ad_order_flow_step_machine_skips_fields_not_applicable_to_kind() {
        let keyword_slot = default_ad_slots()
            .into_iter()
            .find(|s| s.kind == AD_KIND_KEYWORD_RANK)
            .unwrap();
        assert!(ad_kind_uses_keyword(&keyword_slot.kind));
        assert_eq!(ad_order_step_after_keyword(&keyword_slot, "alpha"), "match_mode");
        assert_eq!(ad_order_step_before_external(&keyword_slot), "confirm");

        let mut ext = default_ad_slots()
            .into_iter()
            .find(|s| s.kind == AD_KIND_CHANNEL_AD)
            .unwrap();
        assert!(!ad_kind_uses_keyword(&ext.kind));
        assert_eq!(ad_order_step_before_external(&ext), "target_chat");
        ext.target_chat = "-100123456".into();
        assert_eq!(ad_order_step_before_external(&ext), "content");
    }
}
#[cfg(test)]
mod rank_render_tests {
    use super::*;
    use serde_json::json;

    fn def(key: &str) -> RankingDef {
        RankingDef {
            key: key.into(),
            title: format!("{key}榜"),
            metric: "manual".into(),
            filter: json!({}),
            limit_n: 20,
            enabled: true,
        }
    }

    #[test]
    fn rank_item_sub_formats_peer_and_video() {
        let peer = json!({"username": "web3_alpha_cn", "member_count": 46800, "grade": "A"});
        assert_eq!(rank_item_sub(&peer, "channel"), "@web3_alpha_cn · 46800 人 · 评级 A");
        let video = json!({"source_peer_title": "蓝光原盘", "views": 68400});
        assert_eq!(rank_item_sub(&video, "video"), "来源 蓝光原盘 · 68400 次观看");
    }

    #[test]
    fn ordered_ranking_defs_follow_contract_order() {
        let defs = vec![def("video"), def("group"), def("channel"), def("newcomer")];
        let ordered = ordered_ranking_defs(&defs);
        let keys: Vec<&str> = ordered.iter().map(|d| d.key.as_str()).collect();
        assert_eq!(keys, vec!["newcomer", "channel", "group", "video"]);
    }

    #[test]
    fn ordered_ranking_defs_drops_legacy_and_unknown_defs() {
        let defs = vec![
            def("video"),
            def("most_active_group"),
            def("group"),
            def("channel"),
            def("newcomer"),
        ];
        let keys: Vec<String> = ordered_ranking_defs(&defs).into_iter().map(|d| d.key).collect();
        assert_eq!(keys, vec!["newcomer", "channel", "group", "video"]);
    }

    #[test]
    fn search_text_units_count_fullwidth_as_two() {
        assert_eq!(search_text_units("abc 123"), 7);
        assert_eq!(search_text_units("中文"), 4);
        assert_eq!(search_text_units("a中"), 3);
    }
}




































#[cfg(test)]
mod search_command_tests {
    use super::{command_args, command_head, parse_group_search_command};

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
        assert_eq!(parse_group_search_command("/s 高清"), Some("高清".to_string()));
        assert_eq!(parse_group_search_command("/so 高清 电影"), Some("高清 电影".to_string()));
        assert_eq!(parse_group_search_command("/s@test_bot 高清"), Some("高清".to_string()));
        assert_eq!(parse_group_search_command("/start"), None);
        assert_eq!(parse_group_search_command("/s"), None);
        assert_eq!(parse_group_search_command("普通消息"), None);
    }
}
