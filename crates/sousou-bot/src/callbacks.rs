//! Bot 回调分发器：只认当前 MenuDoc 回调协议。
//!
//! - `v5p:<hash>`：MenuDoc 页面回调
//! - `r:<hash>`：MenuDoc 当前页刷新（重新渲染同一页面）
//! - `a:<action_id>[:key=value...]`：ActionRegistry 动作回调
//! - `s:<qid>:...`：搜索会话分页
//! - `t:<token>`：流量/入群验证令牌回调
use crate::handlers::{BotRuntimeContext, TgBot};
use crate::menu::resolver::MenuMode;
use crate::page_view::PageView;
use crate::telegram_ui::{show_callback_page, tg_display_name};
use crate::result_views::search::{build_search_tracked_links, render_search_page, PageContext};
use crate::render_frame::{actor_from_callback, page_parts_tracked, trace_from_callback_data};
use chrono::Utc;
use sousou_core::*;
use teloxide::prelude::*;
use teloxide::sugar::request::RequestLinkPreviewExt;
use teloxide::types::{CallbackQuery, ParseMode};
use tracing::warn;

async fn show_page(bot: &TgBot, q: &CallbackQuery, ctx: &BotRuntimeContext, page: PageView) {
    let actor = actor_from_callback(q, ctx);
    let trace = trace_from_callback_data(q.data.as_deref());
    let (text, kb) = page_parts_tracked(ctx, &actor, actor.entry_kind, &trace, page).await;
    show_callback_page(bot, q, &text, kb).await;
}

async fn alert(bot: &TgBot, q: &CallbackQuery, text: impl Into<String>) {
    let _ = bot
        .answer_callback_query(q.id.clone())
        .text(text.into())
        .show_alert(true)
        .await;
}

/// `a:<capability>[:args...]`；capability 不允许为空。
fn parse_action(rest: &str) -> (&str, Vec<&str>) {
    let mut it = rest.split(':');
    let capability = it.next().unwrap_or_default();
    (capability, it.collect())
}

pub(crate) async fn handle_callback(
    bot: TgBot,
    q: CallbackQuery,
    ctx: BotRuntimeContext,
) -> std::result::Result<(), teloxide::RequestError> {
    let ctx = crate::handlers::live_ctx(ctx).await;
    if !crate::sub_bot::guard_user_bot_profile(&bot, &ctx, false).await {
        let _ = bot.answer_callback_query(q.id).await;
        return Ok(());
    }
    crate::sub_bot::touch_bot_activity(&ctx).await;
    // 封禁拦截：回调入口统一闸门。
    if let Ok(Some(ban)) = ctx.engine.storage.get_user_ban(q.from.id.0 as i64).await {
        let _ = bot
            .answer_callback_query(q.id.clone())
            .text(format!("⛔ 你的账号已被限制：{}", if ban.reason.is_empty() { "违反平台规则" } else { ban.reason.as_str() }))
            .show_alert(true)
            .await;
        return Ok(());
    }
    // 用户展示资料缓存（昵称 / @username）：回调同样顺手刷新。
    {
        let u = &q.from;
        let nickname = {
            let mut parts: Vec<&str> = Vec::new();
            if !u.first_name.trim().is_empty() {
                parts.push(u.first_name.as_str());
            }
            if let Some(last) = u.last_name.as_deref() {
                if !last.trim().is_empty() {
                    parts.push(last);
                }
            }
            parts.join(" ")
        };
        let _ = ctx
            .engine
            .storage
            .upsert_user_profile(&sousou_core::TgUserProfile {
                tg_user_id: u.id.0 as i64,
                username: u.username.clone().unwrap_or_default(),
                nickname,
            })
            .await;
    }
    let Some(data) = q.data.clone() else {
        return Ok(());
    };
    if let Some(rest) = data.strip_prefix("v5p:") {
        return handle_menu_page(bot, q, ctx, rest).await;
    }
    if let Some(rest) = data.strip_prefix("c:") {
        // 新引擎按钮：点按钮 = 触发那条命令的流程（§2 ButtonBinding::Command）。
        let chat_id = q
            .regular_message()
            .map(|m| m.chat.id)
            .unwrap_or(ChatId(q.from.id.0 as i64));
        let uid = q.from.id.0 as i64;
        crate::handlers::flow_runtime::handle_command_callback(&bot, &ctx, chat_id, uid, rest).await?;
        let _ = bot.answer_callback_query(q.id.clone()).await;
        return Ok(());
    }
    if let Some(rest) = data.strip_prefix("mi:") {
        return crate::handlers::action_runtime::execute_interaction_callback(&bot, &q, &ctx, rest).await;
    }
    if let Some(rest) = data.strip_prefix("a:") {
        return handle_action(bot, q, ctx, rest).await;
    }
    if data.starts_with("s:") {
        return handle_search(bot, q, ctx, &data).await;
    }
    if let Some(token_str) = data.strip_prefix("t:") {
        return handle_traffic_token_callback(bot, q, ctx, token_str).await;
    }
    let _ = bot.answer_callback_query(q.id.clone())
        .text("按钮已失效，请重新打开菜单。")
        .show_alert(true)
        .await;
    Ok(())
}

/// 统一 token 回调：当前承载 `group_verify`；其他 purpose 记为真实 actor 的 `click`。
async fn handle_traffic_token_callback(
    bot: TgBot,
    q: CallbackQuery,
    ctx: BotRuntimeContext,
    token_str: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let actor = actor_from_callback(&q, &ctx);
    let Some(token) = ctx.engine.storage.get_traffic_token(token_str).await.ok().flatten() else {
        alert(&bot, &q, "验证已失效，请重新获取验证按钮。").await;
        return Ok(());
    };
    match token.purpose_enum() {
        Some(TrafficPurpose::GroupVerify) => {
            match crate::group_modules::complete_group_verify(&bot, &ctx, &token, &actor, "callback").await {
                Ok(true) => {
                    let _ = bot
                        .answer_callback_query(q.id)
                        .text("✅ 验证成功，欢迎加入！")
                        .show_alert(true)
                        .await;
                }
                Ok(false) => {
                    alert(&bot, &q, "这枚验证按钮无效、已过期，或你尚未加入目标群组。").await;
                }
                Err(e) => {
                    warn!("group verify callback failed: {e}");
                    alert(&bot, &q, "验证失败，请稍后重试。").await;
                }
            }
        }
        Some(_) => {
            let trace = TrafficRef::from_token(&token);
            let event = TrafficEvent::new(TRAFFIC_EVENT_CLICK, &actor, &trace)
                .with_attribution(AttributionLevel::Direct)
                .with_surface("token_callback")
                .with_target(&token.target_kind, token.target_ref.clone(), token.target_url.clone());
            let _ = ctx.engine.storage.record_traffic_events(&[event]).await;
            let _ = bot.answer_callback_query(q.id).await;
        }
        None => {
            alert(&bot, &q, "未知令牌。").await;
        }
    }
    Ok(())
}

async fn handle_menu_page(
    bot: TgBot,
    q: CallbackQuery,
    ctx: BotRuntimeContext,
    rest: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let uid = q.from.id.0 as i64;
    let name = tg_display_name(&q.from);
    let effective = crate::menu::resolve_effective_menu(&ctx, MenuMode::Published).await;
    let data = format!("v5p:{rest}");
    let Some(page_id) = crate::menu::runtime::resolve_page_callback(&effective.doc, &data) else {
        alert(&bot, &q, "页面已更新，请返回 /start 重试。").await;
        return Ok(());
    };
    let chat_id = q.regular_message().map(|m| m.chat.id.0).unwrap_or(uid);
    match crate::menu::runtime::render_page_with_state(crate::menu::runtime::RenderPageRequest {
        ctx: &ctx, doc: &effective.doc, catalog: crate::menu::catalog(), registry: crate::menu::action_registry(),
        page_id: page_id.as_str(), uid, display_name: &name, chat_id: Some(chat_id),
        runtime_inputs: &std::collections::BTreeMap::new(),
    }).await {
        Ok(page) => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            show_page(&bot, &q, &ctx, page).await;
        }
        Err(err) => {
            warn!("menu page render failed: {err}");
            alert(&bot, &q, "页面暂时无法显示，请返回 /start 重试。").await;
        }
    }
    Ok(())
}

async fn handle_action(
    bot: TgBot,
    q: CallbackQuery,
    ctx: BotRuntimeContext,
    rest: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    let (action_id, args) = parse_action(rest);
    let Some((resolved_id, input)) =
        crate::handlers::action_runtime::resolve_action_callback(action_id, &args)
    else {
        let _ = bot.answer_callback_query(q.id.clone())
            .text("按钮已失效，请重新打开菜单。")
            .show_alert(true)
            .await;
        return Ok(());
    };
    crate::handlers::action_runtime::execute_action_callback(&bot, &q, &ctx, &resolved_id, input).await
}

async fn handle_search(
    bot: TgBot,
    q: CallbackQuery,
    ctx: BotRuntimeContext,
    data: &str,
) -> std::result::Result<(), teloxide::RequestError> {
    // s:<search_task_id>:<cat>:<vsub>:<sort>:<page>:<kind>:<minor>
    // 兼容旧 s|qid|... 已发出的消息（qid 可以是旧 query_token 或新 task id）。
    let parsed = crate::result_views::search::parse_search_callback(data);
    let Some(parsed) = parsed else {
        let _ = bot.answer_callback_query(q.id.clone()).text("搜索结果已过期，请重新搜索。").await;
        return Ok(());
    };
    let qid = parsed.qid;
    let cat_str = parsed.cat;
    let vsub_str = parsed.vsub;
    let sort_str = parsed.sort;
    let cursor_str = parsed.cursor.unwrap_or("");
    let kind_str = parsed.kind;
    let minor_filter = parsed.minor;
    let caller = q.from.id.0 as i64;
    let in_group = q
        .regular_message()
        .map(|m| m.chat.is_group() || m.chat.is_supergroup())
        .unwrap_or(false);
    let group_chat_id = q.regular_message().map(|m| m.chat.id.0);
    let actor = actor_from_callback(&q, &ctx);

    let search_task = if let Ok(task_id) = qid.parse::<i64>() {
        ctx.engine.storage.get_search_task(task_id).await.ok().flatten()
    } else {
        ctx.engine.storage.get_search_task_by_token(qid).await.ok().flatten()
    };
    if let Some(task) = &search_task {
        let in_own_group = in_group
            && task.source_group_id.is_some()
            && task.source_group_id == group_chat_id;
        if !in_own_group && task.tg_user_id.is_some_and(|uid| uid != caller) {
            alert(&bot, &q, "这不是你的搜索结果，请重新发送关键词。").await;
            return Ok(());
        }
        if task.expires_at.is_some_and(|at| at <= Utc::now()) {
            alert(&bot, &q, "这条搜索已过期，请重新发送关键词。").await;
            return Ok(());
        }
    }
    let raw_query = match &search_task {
        Some(task) if !task.keyword.trim().is_empty() => task.keyword.clone(),
        _ => match ctx.engine.storage.get_query_token(qid).await.ok().flatten() {
            Some(query) => query,
            None => {
                alert(&bot, &q, "这条搜索已过期，请重新发送关键词。").await;
                return Ok(());
            }
        },
    };
    let trace = TrafficRef {
        traffic_token: search_task.as_ref().and_then(|t| t.traffic_token.clone()),
        search_task_id: search_task.as_ref().map(|t| t.id),
        ..Default::default()
    };
    if let Some(task) = &search_task {
        let payload = serde_json::json!({
            "cat": cat_str,
            "vsub": vsub_str,
            "sort": sort_str,
            "cursor": cursor_str,
            "kind": kind_str,
            "minor_filter": minor_filter,
        });
        let event = TrafficEvent::new(TRAFFIC_EVENT_CLICK, &actor, &trace)
            .with_attribution(AttributionLevel::Direct)
            .with_surface("search_callback")
            .with_target("search_page", task.keyword.clone(), "")
            .with_meta(payload);
        let _ = ctx.engine.storage.record_traffic_events(&[event]).await;
    }
    let (branch_filter, kind_from_legacy) = match cat_str {
        "" | "all" => (None, None),
        "video" => (Some("content".to_string()), Some("video")),
        other => (Some(other.to_string()), None),
    };
    let kind_eff: &str = if !kind_str.is_empty() && kind_str != "all" {
        kind_str
    } else {
        kind_from_legacy.unwrap_or("")
    };
    let mut facets = std::collections::BTreeMap::new();
    if !kind_eff.is_empty() {
        facets.insert("kind".to_string(), kind_eff.to_string());
    }
    let entry_kind = search_task
        .as_ref()
        .map(|t| {
            if t.entry_kind.trim().is_empty() {
                actor.entry_kind.as_str().to_string()
            } else {
                t.entry_kind.clone()
            }
        })
        .unwrap_or_else(|| actor.entry_kind.as_str().to_string());
    // U-9：page_size / tg_user_id / bot_profile / bot_username 由 for_bot 统一给出，
    // 这里只覆写翻页特有的筛选、游标、任务归因与回调身份来源。
    let req = SearchRequest {
        category_filter: DocKind::from_str_lossy(cat_str),
        branch_filter,
        video_filter: {
            let parsed = VideoSubFilter::from_code(vsub_str);
            let declared = sousou_algo::vertical::current()
                .quick_filters()
                .iter()
                .any(|(c, _)| *c == vsub_str);
            if vsub_str == "all" || parsed.code() == vsub_str || declared {
                parsed
            } else {
                VideoSubFilter::All
            }
        },
        facets,
        minor_filter,
        sort_mode: SortMode::from_code(sort_str),
        cursor: if cursor_str.is_empty() { None } else { Some(cursor_str.to_string()) },
        record_search_log: false,
        search_task_id: search_task.as_ref().map(|t| t.id),
        entry_kind,
        traffic_token: search_task.as_ref().and_then(|t| t.traffic_token.clone()),
        identity_source: IdentitySource::TelegramCallback.as_str().to_string(),
        ..SearchRequest::for_bot(
            raw_query,
            Some(caller),
            search_task
                .as_ref()
                .and_then(|t| t.source_group_id)
                .or_else(|| if in_group { group_chat_id } else { None }),
            ctx.endpoint.profile_mode,
            ctx.endpoint.username.clone(),
        )
    };
    match ctx.engine.search(req.clone()).await {
        Ok(resp) => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
            let builder = crate::render_frame::live_link_builder(&ctx);
            let tracked = build_search_tracked_links(&resp, &req, &actor, &trace, &builder).await;
            let page = render_search_page(
                &resp,
                &req,
                qid,
                ctx.endpoint.companion_bot_username.as_deref(),
                Some(&tracked),
                if in_group { PageContext::Group } else { PageContext::Private },
            );
            let (html, kb) = page_parts_tracked(&ctx, &actor, actor.entry_kind, &trace, page).await;
            if let Some(message) = q.regular_message() {
                let _ = bot
                    .edit_message_text(message.chat.id, message.id, html)
                    .parse_mode(ParseMode::Html)
                    .disable_link_preview(true)
                    .reply_markup(kb)
                    .await;
            }
        }
        Err(SousouError::InvalidCursor(_)) => {
            alert(&bot, &q, "搜索结果已过期，请重新发送关键词。").await;
        }
        Err(_) => {
            let _ = bot.answer_callback_query(q.id.clone()).await;
        }
    }
    Ok(())
}
