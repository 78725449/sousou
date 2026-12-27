//! 平台运行时接口：Bot 模拟与主品牌只读查询。
//! 菜单/品牌编排属于 `/api/admin/menus*` 系列（见 `console::menu`），这里不再重复。

use super::ApiResult;
use axum::{
    extract::State,
    Json,
};
use serde::Deserialize;
use serde_json::json;
use crate::AdminState;

#[derive(Deserialize)]
pub(super) struct BotSimulateReq {
    pub text: String,
    #[serde(default)]
    pub uid: Option<i64>,
    #[serde(default)]
    pub name: Option<String>,
    /// 可选：真实搜索回调 `s:...`，用于编排预览里实时切换搜索结果页。
    #[serde(default)]
    pub callback: Option<String>,
    /// 限定渲染用的菜单（= 品牌）：预览页选中的菜单，缺省按 BOT 自己的绑定解析。
    #[serde(default)]
    pub menu_id: Option<i64>,
}

/// 手机模拟器的渲染身份：该菜单的第一个绑定 BOT，否则 env 第一个 BOT，再否则占位名。
async fn simulate_username(st: &AdminState, menu_id: Option<i64>) -> String {
    let clean = |raw: &str| raw.trim().trim_start_matches('@').to_ascii_lowercase();
    if let Some(id) = menu_id {
        if let Ok(rows) = st.engine.storage.list_bot_menu_bindings().await {
            if let Some((username, _)) = rows.into_iter().find(|(_, mid)| *mid == id) {
                return username;
            }
        }
    }
    st.config
        .bot_endpoints
        .first()
        .map(|b| clean(&b.username))
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| "sousou_bot".to_string())
}

/// 编排页手机模拟器：调用与线上 Bot 相同的渲染/搜索函数处理一条命令或关键词消息（只读无副作用）。
pub(super) async fn admin_bot_simulate(
    State(st): State<AdminState>,
    Json(req): Json<BotSimulateReq>,
) -> ApiResult {
    let username = simulate_username(&st, req.menu_id).await;
    let uid = req.uid.unwrap_or(0);
    let name = req
        .name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "超级管理员".to_string());
    let page = match req.callback.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(callback) => {
            sousou_bot::admin_api::simulate_bot_search_callback(
                st.engine.clone(),
                st.payment.clone(),
                &username,
                st.config.public_base_url.clone(),
                uid,
                &req.text,
                callback,
                req.menu_id,
            )
            .await
        }
        None => {
            sousou_bot::admin_api::simulate_bot_message(
                st.engine.clone(),
                st.payment.clone(),
                &username,
                st.config.public_base_url.clone(),
                uid,
                &name,
                &req.text,
                req.menu_id,
            )
            .await
        }
    };
    Ok(Json(json!({ "page": page })))
}

/// `GET /api/admin/brand`：主品牌（= 最早创建的菜单的品牌，无菜单则 `Brand::default()`）。
/// 品牌写入口已迁到 `POST /api/admin/menus` / `POST /api/admin/menus/{id}/brand`。
pub(super) async fn admin_get_brand(State(st): State<AdminState>) -> ApiResult {
    let brand = sousou_core::brand::primary_brand(st.engine.storage.as_ref()).await;
    Ok(Json(json!({ "brand": brand })))
}
