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

/// 公开品牌配置（Bot / MiniApp / 后台壳层共用，只读）= 主品牌（最早创建的菜单）。
pub async fn public_brand(State(st): State<AdminState>) -> ApiResult {
    let brand = sousou_core::brand::primary_brand(st.engine.storage.as_ref()).await;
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
    let tasks = sousou_core::queries::webapp_tasks(st.engine.storage.as_ref(), uid, 30).await;
    Ok(Json(json!({ "tasks": tasks })))
}

/// 公开菜单（主 BOT 的菜单）：主 BOT 绑定 → 该菜单的已发布文档；未绑定回退最早创建的菜单。
pub async fn public_menu(State(st): State<AdminState>) -> ApiResult {
    let defs = st.engine.storage.list_ranking_defs().await?;
    let bot_username = st
        .config
        .bot_endpoints
        .iter()
        .find(|b| b.profile_mode == BotProfileMode::FullAccess)
        .or_else(|| st.config.bot_endpoints.first())
        .map(|b| b.username.clone());
    let mut menu_doc = Value::Null;
    if let Some(bot) = bot_username.as_deref() {
        if let Some(menu_id) = st.engine.storage.get_bot_menu_binding(bot).await? {
            if let Some(menu) = st.engine.storage.get_menu(menu_id).await? {
                if let Some(doc) = menu.published_doc {
                    menu_doc = doc;
                }
            }
        }
    }
    if menu_doc.is_null() {
        // 主 BOT 未绑定（或该菜单还没发布过）：回退到最早创建的菜单（主菜单）的已发布文档。
        if let Some(menu) = st.engine.storage.list_menus().await?.into_iter().next() {
            if let Some(doc) = menu.published_doc {
                menu_doc = doc;
            }
        }
    }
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
