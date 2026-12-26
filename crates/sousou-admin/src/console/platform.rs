//! 平台运行时接口：Bot 模拟与品牌配置。
//! 菜单目录属于 /api/admin/bot-menu 的统一响应，不再另设重复接口。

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
}

/// 编排页手机模拟器：调用与线上 Bot 相同的渲染/搜索函数处理一条命令或关键词消息（只读无副作用）。
pub(super) async fn admin_bot_simulate(
    State(st): State<AdminState>,
    Json(req): Json<BotSimulateReq>,
) -> ApiResult {
    let username = st
        .config
        .bot_endpoints
        .first()
        .map(|b| b.username.clone())
        .unwrap_or_else(|| "sousou_bot".to_string());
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
            )
            .await
        }
    };
    Ok(Json(json!({ "page": page })))
}

pub(super) async fn admin_get_brand(State(st): State<AdminState>) -> ApiResult {
    let brand = sousou_core::brand::load_from_storage(st.engine.storage.as_ref()).await;
    Ok(Json(json!({ "brand": brand })))
}

#[derive(Deserialize)]
pub(super) struct BrandSettingsReq {
    pub name: Option<String>,
    pub latin: Option<String>,
    pub official_channel: Option<String>,
    pub backup_bot: Option<String>,
    pub menu_button: Option<String>,
}

/// 系统设置：品牌变量（品牌名 / 英文名 / 官方频道 / 备用号）。
pub(super) async fn admin_set_brand(
    State(st): State<AdminState>,
    Json(req): Json<BrandSettingsReq>,
) -> ApiResult {
    let pairs = [
        (sousou_core::brand::KEY_BRAND_NAME, req.name),
        (sousou_core::brand::KEY_BRAND_LATIN, req.latin),
        (sousou_core::brand::KEY_BRAND_CHANNEL, req.official_channel),
        (sousou_core::brand::KEY_BRAND_BACKUP, req.backup_bot),
        (sousou_core::brand::KEY_BRAND_MENU_BUTTON, req.menu_button),
    ];
    for (key, value) in pairs {
        if let Some(v) = value {
            let v = v.trim().to_string();
            // 留空即恢复默认值（存 null，读取时回退 Brand::default）。
            let stored = if v.is_empty() { json!(null) } else { json!(v) };
            st.engine.storage.put_setting(key, &stored).await?;
        }
    }
    let brand = sousou_core::brand::load_from_storage(st.engine.storage.as_ref()).await;
    Ok(Json(json!({ "ok": true, "brand": brand })))
}
