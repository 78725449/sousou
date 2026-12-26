//! Single search execution pipeline shared by menu actions, manual input,
//! group `/s` commands and admin preview. Delivery differences stay in callers.

use sousou_core::*;

use crate::result_views::search::{build_search_tracked_links, render_search_page, PageContext};
use crate::view_support::query_token;

pub struct SearchOptions {
    pub chat_id: Option<i64>,
    pub chat_title: String,
    pub user_name: String,
    pub source_group_id: Option<i64>,
    pub initial_token: Option<String>,
    pub create_task: bool,
    pub record_search_log: bool,
    pub group_context: bool,
}

impl SearchOptions {
    pub fn action(chat_id: Option<i64>, user_name: impl Into<String>, group_context: bool) -> Self {
        Self {
            chat_id,
            chat_title: if group_context { "群聊".into() } else { "私聊".into() },
            user_name: user_name.into(),
            source_group_id: None,
            initial_token: None,
            create_task: false,
            record_search_log: true,
            group_context,
        }
    }
}

pub enum SearchOutcome {
    Page {
        page: sousou_core::view::PageView,
        task: Option<SearchTask>,
        trace: TrafficRef,
        hit_count: usize,
        elapsed_ms: i64,
    },
    SafetyBlocked {
        task: Option<SearchTask>,
        elapsed_ms: i64,
    },
    Error {
        message: String,
        task: Option<SearchTask>,
        elapsed_ms: i64,
    },
}

pub async fn execute(
    ctx: &dyn crate::context::CapabilityContext,
    actor: &ActorContext,
    query_text: &str,
    opts: SearchOptions,
) -> SearchOutcome {
    let started = std::time::Instant::now();
    let query_text = query_text.trim();
    if query_text.is_empty() {
        return SearchOutcome::Error {
            message: "请输入关键词。".into(),
            task: None,
            elapsed_ms: started.elapsed().as_millis() as i64,
        };
    }
    let uid = actor.tg_user_id.filter(|v| *v > 0);
    let base_token = query_token(query_text);
    let create_task = opts.create_task && !ctx.preview();
    let task = if create_task {
        ctx.engine()
            .storage
            .create_search_task(&SearchTask {
                query_token: base_token.clone(),
                entry_kind: actor.entry_kind.as_str().to_string(),
                traffic_token: opts.initial_token.clone(),
                bot_id: ctx.bot_id(),
                bot_username: ctx.bot_username().to_string(),
                chat_id: opts.chat_id.unwrap_or(0),
                chat_title: opts.chat_title.clone(),
                source_group_id: opts.source_group_id,
                tg_user_id: uid,
                user_name: opts.user_name.clone(),
                keyword: query_text.to_string(),
                filters: serde_json::json!({
                    "sort": "relevance",
                    "page_size": BOT_PAGE_SIZE,
                    "minor_filter": false,
                }),
                status: "running".to_string(),
                ..Default::default()
            })
            .await
            .ok()
    } else {
        None
    };
    let qid = if let Some(t) = &task {
        let unique = t.id.to_string();
        if let Err(e) = ctx.engine().storage.set_search_task_token(t.id, &unique).await {
            tracing::warn!("could not persist search task token: {e}");
        }
        unique
    } else {
        if !ctx.preview() {
            if let Err(e) = ctx.engine().storage.put_query_token(&base_token, query_text).await {
                tracing::warn!("could not persist fallback query token: {e}");
            }
        }
        base_token.clone()
    };
    // U-9：页面尺寸与入口基线字段统一由 SearchRequest::for_bot 给出，这里只覆写
    // 本入口独有的状态（热搜计数、任务归因、actor 的入口/身份来源、流量令牌）。
    let req = SearchRequest {
        record_search_log: opts.record_search_log && !ctx.preview(),
        search_task_id: task.as_ref().map(|t| t.id),
        entry_kind: actor.entry_kind.as_str().to_string(),
        traffic_token: opts.initial_token.clone(),
        identity_source: actor.identity_source.as_str().to_string(),
        ..SearchRequest::for_bot(
            query_text,
            uid,
            opts.source_group_id,
            ctx.profile_mode(),
            ctx.bot_username(),
        )
    };
    let trace = TrafficRef {
        traffic_token: opts.initial_token.clone(),
        search_task_id: task.as_ref().map(|t| t.id),
        ..Default::default()
    };
    match ctx.engine().search(req.clone()).await {
        Ok(resp) => {
            let builder = crate::render_frame::live_link_builder(ctx);
            let tracked = build_search_tracked_links(&resp, &req, actor, &trace, &builder).await;
            let page = render_search_page(
                &resp,
                &req,
                &qid,
                ctx.companion_bot_username(),
                Some(&tracked),
                if opts.group_context { PageContext::Group } else { PageContext::Private },
            );
            SearchOutcome::Page {
                page,
                task,
                trace,
                hit_count: resp.hits.len(),
                elapsed_ms: started.elapsed().as_millis() as i64,
            }
        }
        Err(SousouError::SafetyBlocked(_)) => SearchOutcome::SafetyBlocked {
            task,
            elapsed_ms: started.elapsed().as_millis() as i64,
        },
        Err(e) => SearchOutcome::Error {
            message: e.to_string(),
            task,
            elapsed_ms: started.elapsed().as_millis() as i64,
        },
    }
}

pub async fn complete_failed(
    ctx: &dyn crate::context::CapabilityContext,
    task: &Option<SearchTask>,
    elapsed_ms: i64,
    reason: &str,
) {
    if let Some(t) = task {
        let _ = ctx
            .engine()
            .storage
            .complete_search_task(t.id, "failed", 0, elapsed_ms, None, reason)
            .await;
    }
}

/// 结束一个搜索任务（唯一写入口；handlers 不直接调 `storage`，§4.7 第 4 条）。
///
/// 参数顺序与 `StorageRepository::complete_search_task` 一致；写库失败静默忽略
/// （与迁移前的 `let _ = …` 行为一致）。
pub async fn finish_search_task(
    storage: &dyn sousou_core::StorageRepository,
    task_id: i64,
    status: &str,
    hit_count: i32,
    elapsed_ms: i64,
    message_id: Option<i32>,
    reason: &str,
) {
    let _ = storage
        .complete_search_task(task_id, status, hit_count, elapsed_ms, message_id, reason)
        .await;
}

/// 写入单条漏斗事件（唯一写入口；handlers 不直接调 `storage`，§4.7 第 4 条）。
///
/// 写库失败静默忽略（与迁移前的 `let _ = storage.record_traffic_events(&[e])` 一致）。
pub async fn record_event(
    storage: &dyn sousou_core::StorageRepository,
    event: &sousou_core::TrafficEvent,
) {
    let _ = storage.record_traffic_events(std::slice::from_ref(event)).await;
}

/// 写入短时查询令牌（唯一写入口；handlers 不直接调 `storage`，§4.7 第 4 条）。
///
/// 失败只记日志、不中断调用方（与 `execute` 里 fallback token 的既有处理一致）。
pub async fn put_query_token(
    storage: &dyn sousou_core::StorageRepository,
    token: &str,
    query: &str,
) {
    if let Err(e) = storage.put_query_token(token, query).await {
        tracing::warn!("could not persist query token: {e}");
    }
}
