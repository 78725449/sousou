//! BOT 公共内核：名称归一化、JSON 投影、菜单列解析快照。
//!
//! 被 `bots.rs`（BOT 实例管理）与 `bots_profile.rs`（资料/命令推送）共用，
//! 因此所有跨文件 helper 都是 `pub(super)`（即 `console::bots` 内可见）。

use super::{ApiError, ApiResult};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use sousou_core::*;
use crate::AdminState;

#[derive(Deserialize)]
pub(super) struct BindBotReq {
    pub token: String,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Deserialize)]
pub struct BotNameReq {
    pub name: String,
}

#[derive(Deserialize)]
pub struct BotActiveReq {
    pub active: bool,
}

pub(super) fn bot_instance_json(
    i: &BotInstance,
    brand: &sousou_core::brand::Brand,
    active_users: i64,
    last_active_at: Option<DateTime<Utc>>,
) -> Value {
    let is_user = i.owner_tg_uid.is_some();
    let beneficiary = if is_user {
        format!("用户 {}", i.owner_tg_uid.unwrap_or(0))
    } else {
        brand.name.clone()
    };
    json!({
        "bot_username": i.bot_username,
        "bot_id": i.bot_id,
        "owner_tg_uid": i.owner_tg_uid,
        "parent_bot_username": i.parent_bot_username,
        "kind": if is_user { "user" } else { "system" },
        "managed_by": "db",
        "beneficiary": beneficiary,
        "bot_name": i.bot_name,
        "token_masked": i.token_masked,
        "profile_mode": i.profile_mode.as_str(),
        "is_active": i.is_active,
        "profile_aligned": i.profile_aligned,
        "profile_drift": i.profile_drift,
        "revenue_enabled": i.revenue_enabled,
        "last_profile_check_at": i.last_profile_check_at,
        "last_seen_at": i.last_seen_at,
        "last_active_at": last_active_at,
        "active_users": active_users,
        "created_at": i.created_at,
        "updated_at": i.updated_at,
        "can_edit": true,
    })
}

pub(super) fn env_bot_json(
    ep: &BotEndpointConfig,
    brand: &sousou_core::brand::Brand,
    active_users: i64,
    last_active_at: Option<DateTime<Utc>>,
) -> Value {
    json!({
        "bot_username": ep.username,
        "bot_id": Value::Null,
        "owner_tg_uid": Value::Null,
        "kind": "system",
        "managed_by": "env",
        "beneficiary": brand.name,
        "bot_name": "",
        "token_masked": "环境变量",
        "profile_mode": ep.profile_mode.as_str(),
        "is_active": true,
        "profile_aligned": true,
        "profile_drift": [],
        "revenue_enabled": true,
        "last_profile_check_at": Value::Null,
        "last_seen_at": Value::Null,
        "last_active_at": last_active_at,
        "active_users": active_users,
        "created_at": Value::Null,
        "updated_at": Value::Null,
        "can_edit": false,
    })
}

pub(super) fn sub_bot_policy_json(brand: &sousou_core::brand::Brand) -> Value {
    json!({
        // 品牌只剩品牌名（§1：品牌只有 name / official_channel / menu_button），
        // 子 BOT 名称关键词 = 品牌名。
        "brand": { "name": brand.name },
        "name_keywords": [brand.name],
        "default_name": sousou_core::bot_profile::default_sub_bot_name(brand),
        "max_per_user": sousou_core::bot_profile::MAX_SUB_BOTS_PER_USER,
        "token_encryption_configured": std::env::var(sousou_core::token_crypto::TOKEN_ENC_KEY_ENV)
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false),
    })
}

pub(super) async fn owned_sub_bot(
    st: &AdminState,
    username: &str,
    owner_uid: Option<i64>,
) -> std::result::Result<BotInstance, ApiError> {
    let inst = st
        .engine
        .storage
        .get_bot_instance(username)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("bot @{username}")))?;
    if let Some(uid) = owner_uid {
        if inst.owner_tg_uid != Some(uid) {
            return Err(ApiError::new(StatusCode::FORBIDDEN, "not your bot"));
        }
    }
    Ok(inst)
}

#[derive(Deserialize, Default)]
pub(super) struct BotInstancesQuery {
    pub channel: Option<String>,
    pub beneficiary: Option<String>,
    pub status: Option<String>,
    pub q: Option<String>,
    /// 分页：all | system | clone（系统 BOT / 克隆 BOT）。
    pub tab: Option<String>,
    /// 按来源（owner uid）过滤克隆 BOT。
    pub source: Option<String>,
}

/// `bot_username` 归一化（唯一实现在 `sousou_core::normalize_public_username`）：
/// 去空白、去 @、小写，与存储层 bindings key 一致。
pub(super) fn norm_bot(username: &str) -> String {
    normalize_public_username(username)
}

/// 主 BOT = env 第一个 BOT（§9.3，小写去 @）。
pub(super) fn main_bot_username(st: &AdminState) -> String {
    st.config
        .bot_endpoints
        .first()
        .map(|b| norm_bot(&b.username))
        .unwrap_or_default()
}

/// 系统 BOT 用户名集合：env `bot_endpoints` + DB 系统实例（`owner_tg_uid.is_none()`）。
pub(super) fn system_bot_names(st: &AdminState, instances: &[BotInstance]) -> std::collections::BTreeSet<String> {
    st.config
        .bot_endpoints
        .iter()
        .map(|b| norm_bot(&b.username))
        .chain(
            instances
                .iter()
                .filter(|i| i.owner_tg_uid.is_none())
                .map(|i| norm_bot(&i.bot_username)),
        )
        .filter(|u| !u.is_empty())
        .collect()
}

/// 菜单列解析快照：**同一套规则**在 `sousou_core::menu::resolve::BotMenuDirectory`，
/// 这里只做「一次加载 + 逐行纯内存查询」的后台适配（不重复实现解析链）。
pub(super) struct MenuColumns {
    directory: sousou_core::menu::BotMenuDirectory,
}

impl MenuColumns {
    pub(super) async fn load(st: &AdminState, instances: &[BotInstance]) -> Self {
        let menus = st.engine.storage.list_menus().await.unwrap_or_default();
        let bindings = st.engine.storage.list_bot_menu_bindings().await.unwrap_or_default();
        let env: Vec<String> = st.config.bot_endpoints.iter().map(|b| b.username.clone()).collect();
        Self { directory: sousou_core::menu::BotMenuDirectory::new(menus, &bindings, instances, &env) }
    }

    /// 系统 BOT 用户名集合（env + DB 系统实例）。
    pub(super) fn system_bots(&self) -> &std::collections::BTreeSet<String> {
        self.directory.system_bots()
    }

    /// (menu_id, menu_name, menu_inherited_from)，规则见契约 §9.3。
    pub(super) fn resolve(&self, _instance: Option<&BotInstance>, username: &str) -> (Option<i64>, Option<String>, Option<String>) {
        let res = self.directory.resolve(username);
        let menu_id = res.menu.as_ref().map(|m| m.id);
        let menu_name = res.menu.as_ref().map(|m| m.brand_name.clone());
        (menu_id, menu_name, res.inherited_from)
    }
}

pub(super) fn insert_menu_columns(row: &mut Value, cols: &(Option<i64>, Option<String>, Option<String>)) {
    if let Some(obj) = row.as_object_mut() {
        obj.insert("menu_id".to_string(), json!(cols.0));
        obj.insert("menu_name".to_string(), json!(cols.1));
        obj.insert("menu_inherited_from".to_string(), json!(cols.2));
    }
}

pub(super) fn bot_active_count(map: &HashMap<String, i64>, username: &str) -> i64 {
    map.get(&username.trim().trim_start_matches('@').to_ascii_lowercase())
        .copied()
        .unwrap_or(0)
}

// ----------------------------------------------------------------------------
// MiniApp「我的 → 我的机器人」：只读列表 + 改名/启停/解绑（Token 绑定只在 Bot 对话内）
// ----------------------------------------------------------------------------

pub async fn webapp_list_bots(headers: HeaderMap, State(st): State<AdminState>) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let brand = sousou_core::brand::primary_brand(st.engine.storage.as_ref()).await;
    let instances = st.engine.storage.list_bot_instances().await?;
    let mine: Vec<&BotInstance> = instances
        .iter()
        .filter(|i| i.owner_tg_uid == Some(session.uid))
        .collect();
    let mut out = sub_bot_policy_json(&brand);
    if let Some(obj) = out.as_object_mut() {
        obj.insert(
            "bots".to_string(),
            Value::Array(mine.iter().map(|i| bot_instance_json(i, &brand, 0, i.last_seen_at)).collect()),
        );
    }
    Ok(Json(out))
}

pub async fn webapp_set_bot_active(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Path(username): Path<String>,
    Json(req): Json<BotActiveReq>,
) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let inst = owned_sub_bot(&st, &username, Some(session.uid)).await?;
    let updated = st
        .engine
        .storage
        .set_bot_instance_active(&inst.bot_username, req.active)
        .await?;
    if !updated {
        return Err(ApiError::not_found(format!("bot @{username}")));
    }
    Ok(Json(json!({ "ok": true, "active": req.active })))
}

pub async fn webapp_delete_bot(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Path(username): Path<String>,
) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let inst = owned_sub_bot(&st, &username, Some(session.uid)).await?;
    let deleted = st.engine.storage.delete_bot_instance(&inst.bot_username).await?;
    if !deleted {
        return Err(ApiError::not_found(format!("bot @{username}")));
    }
    Ok(Json(json!({ "ok": true })))
}
