//! Inline 查询、Inline 点击回写与 Bot 命令/资料配置模块。
//! 从 handlers.rs 按 Inline 用例纵切。

use super::*;

/// Inline feedback (enable with BotFather /setinlinefeedback): the result a user
/// actually picked is recorded as the semantic `inline_chosen` traffic event. `record_click`
/// also updates the internal ranking/taste signal; that mixed learning counter is not a
/// clean funnel click metric (see `summarize_traffic_funnel`).
pub(super) async fn handle_chosen_inline_result(
    r: ChosenInlineResult,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx).await;
    let mut doc_id: Option<String> = None;
    let mut trace = TrafficRef::default();
    if let Some(token_str) = r.result_id.strip_prefix("t:") {
        if let Ok(Some(row)) = ctx.engine.storage.get_traffic_token(token_str).await {
            if row.purpose == TrafficPurpose::ResultOpen.as_str() {
                doc_id = Some(row.target_ref.clone());
                trace = TrafficRef::from_token(&row);
            }
        }
    }
    if doc_id.is_none() {
        doc_id = r.result_id.strip_prefix("d:").map(str::to_string);
    }
    if let Some(doc_id) = doc_id {
        if let Ok(Some(doc)) = ctx.engine.storage.get_document(&doc_id).await {
            let _ = ctx
                .engine
                .storage
                .record_click(&doc.doc_id, Some(r.from.id.0 as i64), doc.doc_kind)
                .await;
            let actor = ActorContext {
                tg_user_id: Some(r.from.id.0 as i64),
                identity_source: IdentitySource::TelegramChosenInlineResult,
                bot_id: ctx.bot_id,
                bot_username: ctx.endpoint.username.clone(),
                chat_id: None,
                chat_type: ChatKind::Unknown,
                entry_kind: EntryKind::InlineQuery,
                display_name: r.from.full_name(),
            };
            let mut event = TrafficEvent::new(TRAFFIC_EVENT_INLINE_CHOSEN, &actor, &trace)
                .with_attribution(AttributionLevel::Direct)
                .with_surface("inline_query")
                .with_target("doc", doc.doc_id.clone(), doc.url.clone());
            event.source_chat_id = None;
            crate::features::search::service::record_event(ctx.engine.storage.as_ref(), &event).await;
        }
    }
    Ok(())
}

/// Sets per-scope command menus (shared by system bots and user-cloned bots).
///
/// `overrides` = 该 BOT 菜单的 `copy_override` 行：`command.description` 命中的
/// 覆盖值优先于代码默认（§3 话术）。读不到就传 `&[]`（代码默认照常）。
pub(super) async fn configure_bot_commands(
    bot: &TgBot,
    brand: &crate::brand::Brand,
    overrides: &[sousou_core::flow::CopyOverride],
) {
    // 新模型（§11 步骤 6）：命令菜单的投影来自 `commands::registry`（flow 注册表），
    // 按 `scope` 分：私聊 → `Bot`；群（成员/管理员分开）；频道。
    let Ok(engine) = crate::commands::registry::engine() else { return };
    let project = |scope: sousou_core::flow::EntryScope, admin_only: bool| -> Vec<teloxide::types::BotCommand> {
        let mut out: Vec<teloxide::types::BotCommand> = engine
            .commands_in_scope(scope)
            .filter(|c| c.admin_only == admin_only)
            .map(|c| teloxide::types::BotCommand {
                command: c.name.clone(),
                description: brand.expand(crate::handlers::flow_overrides::command_description(
                    overrides, &c.name, &c.description,
                )),
            })
            .collect();
        out.sort_by(|a, b| a.command.cmp(&b.command));
        out
    };
    let private = project(sousou_core::flow::EntryScope::Bot, false);
    let group_members = project(sousou_core::flow::EntryScope::Group, false);
    let group_admins = project(sousou_core::flow::EntryScope::Group, true);
    let _ = bot.set_my_commands(private).scope(BotCommandScope::AllPrivateChats).await;
    let _ = bot.set_my_commands(group_members).scope(BotCommandScope::AllGroupChats).await;
    let _ = bot.set_my_commands(group_admins).scope(BotCommandScope::AllChatAdministrators).await;
}

/// Sets per-scope command menus and applies the shared Bot profile (system-managed bots only).
pub(super) async fn configure_bot_profile(
    bot: &TgBot,
    brand: &crate::brand::Brand,
    overrides: &[sousou_core::flow::CopyOverride],
    profile: &crate::profile::ResolvedBotProfile,
    token: &str,
) {
    configure_bot_commands(bot, brand, overrides).await;
    if let Err(e) = crate::profile::push_to_token(token, profile).await {
        tracing::warn!(error = %e, "push bot profile failed");
    }
    // Bot API 10.5：系统级 BOT 用自身 Token 自动开启 Bot Management Mode（克隆页「点击此处」快捷创建依赖它）。
    if let Err(e) = crate::managed_bots::enable_management_mode(token).await {
        tracing::warn!(error = %e, "enable Bot Management Mode failed");
    }
}


pub(super) async fn handle_inline_query(
    bot: TgBot,
    q: InlineQuery,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = live_ctx(ctx).await;
    if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, false).await {
        let _ = bot
            .answer_inline_query(q.id, Vec::<InlineQueryResult>::new())
            .await;
        return Ok(());
    }
    crate::sub_bot::touch_bot_activity(&ctx).await;
    let query_str = q.query.trim();
    if query_str.is_empty() {
        // No query yet: offer a shortcut into the bot instead of an empty list.
        bot.answer_inline_query(q.id, Vec::<InlineQueryResult>::new())
            .button(InlineQueryResultsButton {
                text: format!("🔍 输入关键词搜索，或点此打开{}", ctx.brand.name),
                kind: InlineQueryResultsButtonKind::StartParameter("inline".into()),
            })
            .cache_time(300)
            .await?;
        return Ok(());
    }

    // Telegram inline 的 `offset` 直接携带我们签发的版本化游标（首页为空字符串）。
    let cursor = if q.offset.trim().is_empty() {
        None
    } else {
        Some(q.offset.clone())
    };
    let actor = ActorContext {
        tg_user_id: Some(q.from.id.0 as i64),
        identity_source: IdentitySource::TelegramInlineQuery,
        bot_id: ctx.bot_id,
        bot_username: ctx.endpoint.username.clone(),
        chat_id: None,
        chat_type: ChatKind::Unknown,
        entry_kind: EntryKind::InlineQuery,
        display_name: q.from.full_name(),
    };
    // U-9：page_size / 入口类型 / 身份来源 / record_search_log 由 for_inline 统一给出。
    let req = SearchRequest {
        cursor,
        ..SearchRequest::for_inline(
            query_str,
            q.from.id.0 as i64,
            ctx.endpoint.profile_mode,
            ctx.endpoint.username.clone(),
        )
    };

    let Ok(resp) = ctx.engine.search(req).await else {
        return Ok(());
    };
    let builder = crate::render_frame::live_link_builder(&ctx);
    let query_norm = normalize_keyword(query_str);
    let mut result_tokens: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for hit in &resp.hits {
        let d = &hit.document;
        if let Ok(token) = builder
            .mint_token(&MintRequest {
                actor: &actor,
                trace: &TrafficRef::default(),
                purpose: TrafficPurpose::ResultOpen,
                target_kind: "doc",
                target_ref: &d.doc_id,
                target_url: &d.url,
                entry_kind: EntryKind::InlineQuery,
                meta: serde_json::json!({ "query_norm": query_norm, "surface": "inline_query" }),
            })
            .await
        {
            result_tokens.insert(d.doc_id.clone(), token.token);
        }
    }
    let start_param = match builder
        .search_deep_link(&actor, &TrafficRef::default(), query_str, EntryKind::InlineQuery, "")
        .await
        .ok()
        .flatten()
        .and_then(|url| url.split("start=").nth(1).map(str::to_string))
    {
        Some(param) => param,
        None => {
            let token = query_token(query_str);
            crate::features::search::service::put_query_token(
                ctx.engine.storage.as_ref(), &token, query_str,
            ).await;
            format!("q_{token}")
        }
    };

    let articles: Vec<InlineQueryResult> = resp
        .hits
        .iter()
        .map(|hit| {
            let d = &hit.document;
            let title = clean_title(&d.title, &d.peer_title, 60);
            let mut desc = vec![d.peer_title.clone()];
            if let Some(dur) = d.media_meta.human_duration() {
                desc.push(dur);
            }
            if hit.impersonation_warning {
                desc.push("⚠️ 疑似高仿".into());
            }
            let desc = desc.join(" · ");
            let href = d.url.clone();
            let msg_html = format!(
                "{} <a href=\"{}\">{}</a>\n<i>{}</i>",
                d.doc_kind.icon(),
                escape_html(&href),
                escape_html(&title),
                escape_html(&desc)
            );
            // 结果 id 携带统一 traffic token（`t:<token>`，36 字节），chosen_inline_result 据此拿到链路。
            let id = result_tokens
                .get(&d.doc_id)
                .map(|token| format!("t:{token}"))
                .unwrap_or_else(|| {
                    if d.doc_id.len() <= 62 {
                        format!("d:{}", d.doc_id)
                    } else {
                        format!("h:{}", query_token(&d.doc_id))
                    }
                });
            let item = InlineQueryResultArticle::new(
                id,
                format!("{} {}", d.doc_kind.icon(), title),
                InputMessageContent::Text(
                    InputMessageContentText::new(msg_html).parse_mode(ParseMode::Html),
                ),
            )
            .description(desc);
            InlineQueryResult::Article(item)
        })
        .collect();

    let mut answer = bot
        .answer_inline_query(q.id, articles)
        // Results use the searcher's category affinity, so they are personal.
        .is_personal(true)
        .cache_time(60)
        .button(InlineQueryResultsButton {
            text: format!("在机器人里看「{}」的全部结果", truncate_chars(query_str, 12)),
            kind: InlineQueryResultsButtonKind::StartParameter(start_param),
        });
    if let Some(next) = resp.next_cursor.as_deref() {
        answer = answer.next_offset(next.to_string());
    }
    answer.await?;
    Ok(())
}

use crate::view_support::truncate_chars;
