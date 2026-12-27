//! BOT 的 API 形状：后台 / MiniApp 共用的请求体与 JSON 行投影。
//!
//! 只管「字段怎么进出接口」，不做归属校验、不查菜单目录；
//! 名称归一化与菜单/归属解析在 `bots_directory.rs`，端点在 `bots_instances.rs` / `bots_profile.rs` / `webapp.rs`。

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use sousou_core::*;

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
