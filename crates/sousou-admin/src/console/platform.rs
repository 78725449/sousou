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

/// 编排预览与手机模拟共用的渲染身份：该菜单的第一个绑定 BOT，否则 env 第一个 BOT，
/// 再否则占位名 `sousou_bot`。`console::menu::admin_preview_bot_menu` 也走这里。
pub(super) async fn simulate_username(st: &AdminState, menu_id: Option<i64>) -> String {
    if let Some(id) = menu_id
        && let Ok(rows) = st.engine.storage.list_bot_menu_bindings().await
        && let Some((username, _)) = rows.into_iter().find(|(_, mid)| *mid == id)
    {
        return username;
    }
    st.config
        .bot_endpoints
        .first()
        .map(|b| sousou_core::peer_identity::normalize_public_username(&b.username))
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| "sousou_bot".to_string())
}

/// 构造预览/模拟请求（5 个 admin_api 预览入口共用一份请求结构）。
pub(super) fn preview_request(
    st: &AdminState,
    username: String,
    uid: i64,
    display_name: String,
    mode: &str,
    menu_id: Option<i64>,
) -> sousou_bot::admin_api::PreviewRequest {
    sousou_bot::admin_api::PreviewRequest {
        engine: st.engine.clone(),
        payment: st.payment.clone(),
        username,
        public_base_url: st.config.public_base_url.clone(),
        uid,
        display_name,
        mode: mode.to_string(),
        menu_id,
    }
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
    let request = preview_request(&st, username, uid, name, "published", req.menu_id);
    let page = match req.callback.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(callback) => {
            sousou_bot::admin_api::simulate_bot_search_callback(request, &req.text, callback).await
        }
        None => sousou_bot::admin_api::simulate_bot_message(request, &req.text).await,
    };
    Ok(Json(json!({ "page": page })))
}

/// `GET /api/admin/brand`：主品牌（= 最早创建的菜单的品牌，无菜单则 `Brand::default()`）。
/// 品牌写入口已迁到 `POST /api/admin/menus` / `POST /api/admin/menus/{id}/brand`。
pub(super) async fn admin_get_brand(State(st): State<AdminState>) -> ApiResult {
    let brand = sousou_core::brand::primary_brand(st.engine.storage.as_ref()).await;
    Ok(Json(json!({ "brand": brand })))
}
