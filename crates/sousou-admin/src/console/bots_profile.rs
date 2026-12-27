//! BOT 资料 / 命令推送：Bot API 资料配置、子 BOT 名称校验与 Telegram 资料下发。
//!
//! 只做「资料」这一纵切；实例 CRUD 在 `bots.rs`，公共投影在 `bots_shared.rs`。

use super::{audit, ApiError, ApiResult};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use sousou_core::*;
use crate::AdminState;

use super::bots_shared::{
    bot_instance_json, main_bot_username, norm_bot, owned_sub_bot, sub_bot_policy_json,
    system_bot_names, BotNameReq, MenuColumns,
};

/// 绑定错误 → HTTP 状态码（Token 无效/名称不合法 400、冲突/超配额 409、资料同步失败 502）。
pub(super) fn bind_error_to_api(e: sousou_bot::admin_api::BindBotError) -> ApiError {
    use sousou_bot::admin_api::BindBotError;
    match e {
        BindBotError::InvalidToken(m) | BindBotError::InvalidName(m) => ApiError::bad_request(m),
        BindBotError::Encryption(m) => ApiError::new(StatusCode::SERVICE_UNAVAILABLE, m),
        BindBotError::Conflict(m) | BindBotError::QuotaExceeded(m) => {
            ApiError::new(StatusCode::CONFLICT, m)
        }
        BindBotError::ProfileSync(m) => {
            ApiError::new(StatusCode::BAD_GATEWAY, format!("同步 Telegram 资料失败：{m}"))
        }
        BindBotError::Storage(m) => ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, m),
    }
}

/// 更新实例名称并立即向 Telegram 推送新资料；推送失败时保留已保存名称但标记未对齐。
pub(super) async fn rename_sub_bot_instance(
    st: &AdminState,
    inst: &BotInstance,
    raw_name: &str,
) -> std::result::Result<BotInstance, ApiError> {
    // 名称关键词按该 BOT 自己的品牌（BOT → 绑定 → 菜单 → 品牌）。
    let brand = sousou_core::brand::brand_for_bot(st.engine.storage.as_ref(), &inst.bot_username).await;
    let name = sousou_core::bot_profile::validate_sub_bot_name(raw_name, &brand)
        .map_err(ApiError::bad_request)?;
    let mut next = inst.clone();
    next.bot_name = name.clone();
    next.updated_at = Utc::now();
    let saved = st.engine.storage.upsert_bot_instance(&next).await?;
    let token = sousou_core::token_crypto::decrypt_token(&saved.token_cipher)
        .map_err(|e| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, e))?;
    let global_profile = sousou_core::bot_profile::load_from_storage(st.engine.storage.as_ref()).await;
    let resolved = sousou_core::bot_profile::named_profile(&global_profile, &brand, &name);
    match sousou_bot::admin_api::push_to_token(&token, &resolved).await {
        Ok(()) => {
            let _ = st
                .engine
                .storage
                .set_bot_instance_profile_state(&saved.bot_username, true, &[], true)
                .await;
            Ok(st
                .engine
                .storage
                .get_bot_instance(&saved.bot_username)
                .await?
                .unwrap_or(saved))
        }
        Err(e) => {
            let _ = st
                .engine
                .storage
                .set_bot_instance_profile_state(&saved.bot_username, false, &[], false)
                .await;
            Err(ApiError::new(
                StatusCode::BAD_GATEWAY,
                format!("名称已保存，但同步 Telegram 资料失败：{e}"),
            ))
        }
    }
}

#[derive(Deserialize)]
pub(super) struct BotProfileReq {
    pub name: Option<String>,
    pub short_description: Option<String>,
    pub description: Option<String>,
}

/// Bot 资料页配置（Bot API: setMyName / setMyShortDescription / setMyDescription）。
/// 与未来用户克隆 Bot 共用同一份 `sousou_core::bot_profile::BotProfile` 契约。
pub async fn admin_get_bot_profile(State(st): State<AdminState>) -> ApiResult {
    let brand = sousou_core::brand::primary_brand(st.engine.storage.as_ref()).await;
    let profile = sousou_core::bot_profile::load_from_storage(st.engine.storage.as_ref()).await;
    let resolved = profile.resolved(&brand);
    let username = st
        .config
        .bot_endpoints
        .first()
        .map(|b| b.username.clone())
        .unwrap_or_default();
    Ok(Json(json!({
        "profile": profile,
        "resolved": resolved,
        "defaults": sousou_core::bot_profile::BotProfile::default(),
        "limits": {
            "name": sousou_core::bot_profile::NAME_MAX_CHARS,
            "short_description": sousou_core::bot_profile::SHORT_DESCRIPTION_MAX_CHARS,
            "description": sousou_core::bot_profile::DESCRIPTION_MAX_CHARS,
        },
        "username": username,
        "menu_button": brand.menu_button_text(),
        "sub_bot": sub_bot_policy_json(&brand),
    })))
}

pub async fn admin_set_bot_profile(
    State(st): State<AdminState>,
    Json(req): Json<BotProfileReq>,
) -> ApiResult {
    let pairs = [
        (sousou_core::bot_profile::KEY_PROFILE_NAME, req.name),
        (sousou_core::bot_profile::KEY_PROFILE_SHORT_DESCRIPTION, req.short_description),
        (sousou_core::bot_profile::KEY_PROFILE_DESCRIPTION, req.description),
    ];
    for (key, value) in pairs {
        if let Some(v) = value {
            let v = v.trim().to_string();
            let stored = if v.is_empty() { json!(null) } else { json!(v) };
            st.engine.storage.put_setting(key, &stored).await?;
        }
    }
    // 主品牌只用于响应里的默认解析结果；推送时每个 BOT 用自己的品牌。
    let brand = sousou_core::brand::primary_brand(st.engine.storage.as_ref()).await;
    let profile = sousou_core::bot_profile::load_from_storage(st.engine.storage.as_ref()).await;
    let resolved = profile.resolved(&brand);
    let mut synced = 0usize;
    let mut errors = Vec::new();
    // env BOT：逐个按 brand_for_bot 解析品牌再下发（BOT → 绑定 → 菜单 → 品牌）。
    for ep in &st.config.bot_endpoints {
        if ep.token.trim().is_empty() {
            continue;
        }
        let ep_brand = sousou_core::brand::brand_for_bot(st.engine.storage.as_ref(), &ep.username).await;
        let ep_resolved = profile.resolved(&ep_brand);
        match sousou_bot::admin_api::push_to_token(&ep.token, &ep_resolved).await {
            Ok(()) => synced += 1,
            Err(e) => errors.push(format!("@{}: {}", ep.username, e)),
        }
    }
    // 子 Bot：名称保留各自自定义名，简介/描述强制跟随平台模板（按各自品牌展开）。
    if let Ok(instances) = st.engine.storage.list_bot_instances().await {
        for inst in instances.into_iter().filter(|i| i.is_active) {
            let Ok(token) = sousou_core::token_crypto::decrypt_token(&inst.token_cipher) else {
                tracing::warn!(
                    "skip profile sync for sub-bot @{}: token decrypt failed",
                    inst.bot_username
                );
                continue;
            };
            let inst_brand =
                sousou_core::brand::brand_for_bot(st.engine.storage.as_ref(), &inst.bot_username).await;
            let name = match sousou_core::bot_profile::validate_sub_bot_name(&inst.bot_name, &inst_brand) {
                Ok(name) => name,
                Err(e) => {
                    errors.push(format!("@{}: {e}", inst.bot_username));
                    let _ = st
                        .engine
                        .storage
                        .set_bot_instance_profile_state(
                            &inst.bot_username,
                            false,
                            &["name".to_string()],
                            false,
                        )
                        .await;
                    continue;
                }
            };
            let expected = sousou_core::bot_profile::named_profile(&profile, &inst_brand, &name);
            match sousou_bot::admin_api::push_to_token(&token, &expected).await {
                Ok(()) => {
                    synced += 1;
                    let _ = st
                        .engine
                        .storage
                        .set_bot_instance_profile_state(&inst.bot_username, true, &[], true)
                        .await;
                }
                Err(e) => {
                    errors.push(format!("@{}: {}", inst.bot_username, e));
                    let _ = st
                        .engine
                        .storage
                        .set_bot_instance_profile_state(&inst.bot_username, false, &[], false)
                        .await;
                }
            }
        }
    }
    Ok(Json(json!({
        "ok": true,
        "profile": profile,
        "resolved": resolved,
        "synced": synced,
        "errors": errors,
    })))
}

pub async fn admin_sync_bot_instance_profile(
    State(st): State<AdminState>,
    Path(username): Path<String>,
) -> ApiResult {
    let inst = owned_sub_bot(&st, &username, None).await?;
    let brand = sousou_core::brand::brand_for_bot(st.engine.storage.as_ref(), &inst.bot_username).await;
    let name = sousou_core::bot_profile::validate_sub_bot_name(&inst.bot_name, &brand)
        .map_err(ApiError::bad_request)?;
    let token = sousou_core::token_crypto::decrypt_token(&inst.token_cipher)
        .map_err(|e| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, e))?;
    let global_profile = sousou_core::bot_profile::load_from_storage(st.engine.storage.as_ref()).await;
    let resolved = sousou_core::bot_profile::named_profile(&global_profile, &brand, &name);
    if let Err(e) = sousou_bot::admin_api::push_to_token(&token, &resolved).await {
        return Err(ApiError::new(
            StatusCode::BAD_GATEWAY,
            format!("同步 Telegram 资料失败：{e}"),
        ));
    }
    if inst.owner_tg_uid.is_none() {
        if let Err(e) = sousou_bot::admin_api::enable_management_mode(&token).await {
            tracing::warn!("enable Bot Management Mode failed for @{}: {e}", inst.bot_username);
        }
    }
    st.engine
        .storage
        .set_bot_instance_profile_state(&inst.bot_username, true, &[], true)
        .await?;
    let updated = st
        .engine
        .storage
        .get_bot_instance(&inst.bot_username)
        .await?
        .unwrap_or(inst);
    Ok(Json(json!({ "ok": true, "instance": bot_instance_json(&updated, &brand, 0, None) })))
}

// ----------------------------------------------------------------------------
// 菜单绑定（菜单 = 品牌）：系统 BOT 选菜单，克隆 BOT 跟随父 BOT。
// ----------------------------------------------------------------------------

#[derive(Deserialize)]
pub(super) struct BotMenuBindReq {
    #[serde(default)]
    pub menu_id: Option<i64>,
}

/// `POST /api/admin/bot-instances/{username}/menu`：给系统 BOT 绑定菜单（`menu_id: null` = 解绑，
/// 回退主菜单）。克隆 BOT 跟随父 BOT，不能单独绑定；主 BOT 不能解绑。
pub async fn admin_bind_bot_menu(
    State(st): State<AdminState>,
    Path(username): Path<String>,
    Json(req): Json<BotMenuBindReq>,
) -> ApiResult {
    let username = norm_bot(&username);
    if username.is_empty() {
        return Err(ApiError::bad_request("缺少 BOT 用户名"));
    }
    let instances = st.engine.storage.list_bot_instances().await.unwrap_or_default();
    let instance = instances
        .iter()
        .find(|i| norm_bot(&i.bot_username) == username);
    if instance.is_some_and(|i| i.owner_tg_uid.is_some()) {
        return Err(ApiError::bad_request("克隆 BOT 的菜单跟随父 BOT"));
    }
    let systems = system_bot_names(&st, &instances);
    if !systems.contains(&username) {
        return Err(ApiError::not_found(format!("bot @{username}")));
    }
    // 菜单必须存在（None 之外的 id 校验 404）。
    if let Some(menu_id) = req.menu_id {
        if st.engine.storage.get_menu(menu_id).await?.is_none() {
            return Err(ApiError::not_found(format!("menu {menu_id}")));
        }
    } else if username == main_bot_username(&st) {
        return Err(ApiError::bad_request("主 BOT 不能解绑菜单"));
    }
    st.engine
        .storage
        .set_bot_menu_binding(&username, req.menu_id)
        .await?;
    audit(
        &st,
        "bot_menu.bind",
        &format!("bot:{username}"),
        json!({ "menu_id": req.menu_id }),
    )
    .await;
    let menu_cols = MenuColumns::load(&st, &instances).await;
    let (menu_id, menu_name, menu_inherited_from) =
        menu_cols.resolve(instance, &username);
    Ok(Json(json!({
        "ok": true,
        "username": username,
        "menu_id": menu_id,
        "menu_name": menu_name,
        "menu_inherited_from": menu_inherited_from,
    })))
}

/// MiniApp 改名：只允许改自己名下的克隆 BOT，改名后立即推送 Telegram 资料。
pub async fn webapp_rename_bot(
    headers: axum::http::HeaderMap,
    State(st): State<AdminState>,
    Path(username): Path<String>,
    Json(req): Json<BotNameReq>,
) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let inst = owned_sub_bot(&st, &username, Some(session.uid)).await?;
    let updated = rename_sub_bot_instance(&st, &inst, &req.name).await?;
    let brand = sousou_core::brand::brand_for_bot(st.engine.storage.as_ref(), &updated.bot_username).await;
    Ok(Json(json!({ "ok": true, "instance": bot_instance_json(&updated, &brand, 0, None) })))
}
