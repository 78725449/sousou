//! 公开只读接口：品牌、MiniApp 任务、菜单与榜单快照。
//! 从 console.rs 按公开读取用例纵切，路由继续由 lib.rs 挂载。

use super::{ApiError, ApiResult};
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    Json,
};
use serde_json::{json, Value};
use sousou_core::*;
use crate::AdminState;

/// 公开品牌配置（Bot / MiniApp / 后台壳层共用，只读）。
pub async fn public_brand(State(st): State<AdminState>) -> ApiResult {
    let brand = sousou_bot::brand::load(&st.engine).await;
    Ok(Json(json!({ "brand": brand })))
}

/// MiniApp 任务中心：当前 Telegram 用户的最近搜索任务（需 initData）。
pub async fn webapp_tasks(headers: HeaderMap, State(st): State<AdminState>) -> ApiResult {
    let Some(uid) = crate::webapp_session(&headers, &st).await.map(|s| s.uid) else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let tasks = sousou_bot::queries::user_search_tasks(&st.engine, uid, 30).await;
    let items: Vec<Value> = tasks
        .into_iter()
        .map(|t| {
            json!({
                "id": t.id,
                "keyword": t.keyword,
                "status": t.status,
                "result_count": t.result_count,
                "latency_ms": t.latency_ms,
                "entry_kind": t.entry_kind,
                "created_at": t.created_at,
            })
        })
        .collect();
    Ok(Json(json!({ "tasks": items })))
}

pub async fn public_menu(State(st): State<AdminState>) -> ApiResult {
    let defs = st.engine.storage.list_ranking_defs().await?;
    let bot_username = st
        .config
        .bot_endpoints
        .iter()
        .find(|b| b.profile_mode == BotProfileMode::FullAccess)
        .or_else(|| st.config.bot_endpoints.first())
        .map(|b| b.username.clone());
    let menu_doc = match bot_username.as_deref() {
        Some(bot) => st
            .engine
            .storage
            .get_bot_menu(bot)
            .await?
            .and_then(|m| m.published_doc),
        None => None,
    }
    .unwrap_or_else(|| {
        serde_json::to_value(sousou_bot::menu::defaults::default_menu_doc())
            .unwrap_or_else(|_| json!({}))
    });
    Ok(Json(json!({ "menu_doc": menu_doc, "ranking_defs": defs, "bot_username": bot_username })))
}

/// Public: latest ranking snapshots + content boards (内容总榜及五类内容子榜).
pub async fn public_rankings(State(st): State<AdminState>) -> ApiResult {
    let defs = st.engine.storage.list_ranking_defs().await?;
    let mut out = Vec::new();
    for d in defs.into_iter().filter(|d| d.enabled) {
        let snapshot = st.engine.storage.get_ranking_snapshot(&d.key).await?;
        // 榜单管理的人工条目：算法后置前先作为公开榜单数据；hidden 的不返回。
        let entries: Vec<serde_json::Value> = st
            .engine
            .storage
            .list_ranking_entries(&d.key)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|e| !e.hidden)
            .map(|e| json!({
                "id": e.id,
                "target": e.target,
                "title": if e.title.is_empty() { e.target.clone() } else { e.title },
                "kind": e.kind,
                "sort": e.sort,
                "pinned": e.pinned,
                "score": e.score,
                "meta": e.meta,
            }))
            .collect();
        out.push(json!({ "def": d, "snapshot": snapshot, "entries": entries }));
    }

    // 内容总榜 + 五类子榜与 Bot 榜单页共用 sousou_core::build_content_boards（唯一实现）。
    let content_boards = build_content_boards(st.engine.storage.as_ref()).await;

    Ok(Json(json!({ "rankings": out, "content_boards": content_boards })))
}
