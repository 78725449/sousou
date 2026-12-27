//! BOT 管理与克隆 BOT 模块：系统 BOT、克隆 BOT 分页/增长、MiniApp 我的机器人。
//! 从 console.rs 按 BOT 用例纵切，路由仍由 console::console_routes 统一挂载。

use super::{audit, user_profiles_map, ApiError, ApiResult};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use sousou_core::*;
use crate::AdminState;

// ----------------------------------------------------------------------------
// BOT管理：系统级多 BOT（后台手动添加）+ 用户克隆 BOT（系统 BOT 对话创建）
// 列表列名为「受益人」：系统级=品牌名；用户克隆=克隆用户（渠道收益分成归其所有）
// ----------------------------------------------------------------------------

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

fn bot_instance_json(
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

fn env_bot_json(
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

fn sub_bot_policy_json(brand: &sousou_core::brand::Brand) -> Value {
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

fn bind_error_to_api(e: sousou_bot::admin_api::BindBotError) -> ApiError {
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

async fn owned_sub_bot(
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

/// 更新实例名称并立即向 Telegram 推送新资料；推送失败时保留已保存名称但标记未对齐。
async fn rename_sub_bot_instance(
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

/// `bot_username` 归一化：去空白、去 @、小写（与存储层 bindings 的 key 一致）。
fn norm_bot(username: &str) -> String {
    username.trim().trim_start_matches('@').to_ascii_lowercase()
}

/// 主 BOT = env 第一个 BOT（§9.3，小写去 @）。
fn main_bot_username(st: &AdminState) -> String {
    st.config
        .bot_endpoints
        .first()
        .map(|b| norm_bot(&b.username))
        .unwrap_or_default()
}

/// 系统 BOT 用户名集合：env `bot_endpoints` + DB 系统实例（`owner_tg_uid.is_none()`）。
fn system_bot_names(st: &AdminState, instances: &[BotInstance]) -> std::collections::BTreeSet<String> {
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

/// 菜单列解析所需的快照（每行共用，避免逐行查库）。
struct MenuColumns {
    /// 全部菜单 `id → brand_name`。
    names: HashMap<i64, String>,
    /// 全部绑定 `bot_username → menu_id`。
    bindings: HashMap<String, i64>,
    /// 系统菜单：`list_menus().first()` 的 id（无菜单则 None）。
    primary_id: Option<i64>,
    /// 主 BOT 用户名。
    main_bot: String,
    /// 系统 BOT 用户名集合。
    systems: std::collections::BTreeSet<String>,
}

impl MenuColumns {
    async fn load(st: &AdminState, instances: &[BotInstance]) -> Self {
        let menus = st.engine.storage.list_menus().await.unwrap_or_default();
        let bindings = st
            .engine
            .storage
            .list_bot_menu_bindings()
            .await
            .unwrap_or_default()
            .into_iter()
            .collect::<HashMap<String, i64>>();
        let names = menus.iter().map(|m| (m.id, m.brand_name.clone())).collect();
        Self {
            names,
            bindings,
            primary_id: menus.first().map(|m| m.id),
            main_bot: main_bot_username(st),
            systems: system_bot_names(st, instances),
        }
    }

    fn name_of(&self, menu_id: Option<i64>) -> Option<String> {
        menu_id.and_then(|id| self.names.get(&id).cloned())
    }

    /// (menu_id, menu_name, menu_inherited_from)，规则见契约 §9.3。
    fn resolve(&self, instance: Option<&BotInstance>, username: &str) -> (Option<i64>, Option<String>, Option<String>) {
        let username = norm_bot(username);
        let is_clone = instance.is_some_and(|i| i.owner_tg_uid.is_some());
        if is_clone {
            let owner = instance
                .and_then(|i| i.parent_bot_username.as_deref())
                .map(norm_bot)
                .filter(|p| self.systems.contains(p))
                .unwrap_or_else(|| self.main_bot.clone());
            let menu_id = self.bindings.get(&owner).copied().or(self.primary_id);
            let inherited = if owner.is_empty() { None } else { Some(owner) };
            return (menu_id, self.name_of(menu_id), inherited);
        }
        // 系统 BOT：有绑定用绑定，否则继承主菜单（最早创建的菜单）。
        if let Some(menu_id) = self.bindings.get(&username).copied() {
            return (Some(menu_id), self.name_of(Some(menu_id)), None);
        }
        let menu_id = self.primary_id;
        let inherited = if self.main_bot.is_empty() || self.main_bot == username {
            None
        } else {
            Some(self.main_bot.clone())
        };
        (menu_id, self.name_of(menu_id), inherited)
    }
}

fn insert_menu_columns(row: &mut Value, cols: &(Option<i64>, Option<String>, Option<String>)) {
    if let Some(obj) = row.as_object_mut() {
        obj.insert("menu_id".to_string(), json!(cols.0));
        obj.insert("menu_name".to_string(), json!(cols.1));
        obj.insert("menu_inherited_from".to_string(), json!(cols.2));
    }
}

fn bot_active_count(map: &HashMap<String, i64>, username: &str) -> i64 {
    map.get(&username.trim().trim_start_matches('@').to_ascii_lowercase())
        .copied()
        .unwrap_or(0)
}

/// 克隆 BOT 列表（用户克隆 BOT 专属分页）：来源 = owner 用户（含昵称/@username），
/// 渠道 = 克隆 Bot 自身，类型 = 克隆 BOT，人数 = 近 7 天活跃用户，功能状态 = 启用/资料对齐/收益能力/profile mode。
pub(super) async fn admin_list_cloned_bots(
    State(st): State<AdminState>,
    Query(query): Query<BotInstancesQuery>,
) -> ApiResult {
    let brand = sousou_core::brand::primary_brand(st.engine.storage.as_ref()).await;
    // 克隆 BOT 无有效父 BOT 时回退主 BOT（§9.3）。
    let main_bot_name = main_bot_username(&st);
    let active = st
        .engine
        .storage
        .bot_active_user_counts(7)
        .await
        .unwrap_or_default();
    let last_tasks = st
        .engine
        .storage
        .bot_last_activity_times()
        .await
        .unwrap_or_default();
    let last_task_for = |uname: &str| {
        last_tasks
            .get(&uname.trim().trim_start_matches('@').to_ascii_lowercase())
            .copied()
    };
    let instances = st.engine.storage.list_bot_instances().await?;
    let owners: Vec<i64> = instances.iter().filter_map(|i| i.owner_tg_uid).collect();
    let profiles = user_profiles_map(&st, &owners).await;
    let menu_cols = MenuColumns::load(&st, &instances).await;
    let system_names = &menu_cols.systems;

    let source_filter = query.source.as_deref().and_then(|v| v.trim().parse::<i64>().ok());
    let needle = query
        .q
        .as_deref()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty());
    let status_filter = query
        .status
        .as_deref()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");

    let mut rows: Vec<Value> = Vec::new();
    for i in instances.iter().filter(|i| i.owner_tg_uid.is_some()) {
        let owner = i.owner_tg_uid.unwrap_or(0);
        if let Some(src) = source_filter {
            if owner != src {
                continue;
            }
        }
        let last_active = match (i.last_seen_at, last_task_for(&i.bot_username)) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        let mut row = bot_instance_json(
            i,
            &brand,
            bot_active_count(&active, &i.bot_username),
            last_active,
        );
        insert_menu_columns(&mut row, &menu_cols.resolve(Some(i), &i.bot_username));
        let profile = profiles.get(&owner);
        let parent = i
            .parent_bot_username
            .as_deref()
            .map(|p| p.trim().trim_start_matches('@').to_ascii_lowercase())
            .filter(|p| system_names.contains(p))
            .unwrap_or_else(|| main_bot_name.clone());
        let channel_title = instances
            .iter()
            .find(|x| x.owner_tg_uid.is_none() && x.bot_username.eq_ignore_ascii_case(&parent))
            .map(|x| x.bot_name.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("@{}", parent));
        let beneficiary = json!({
            "uid": owner,
            "nickname": profile.map(|p| p.nickname.clone()).unwrap_or_default(),
            "username": profile.map(|p| p.username.clone()).unwrap_or_default(),
        });
        if let Some(obj) = row.as_object_mut() {
            obj.insert("source_uid".to_string(), json!(owner));
            obj.insert(
                "source_profile".to_string(),
                json!({
                    "nickname": beneficiary["nickname"].clone(),
                    "username": beneficiary["username"].clone(),
                }),
            );
            obj.insert("channel_bot".to_string(), json!({
                "username": parent,
                "title": channel_title,
            }));
            obj.insert("beneficiary".to_string(), beneficiary);
            obj.insert("bot".to_string(), json!({
                "username": i.bot_username,
                "name": i.bot_name,
                "is_active": i.is_active,
            }));
        }
        if let Some(stf) = status_filter.as_deref() {
            match stf {
                "active" if !i.is_active => continue,
                "inactive" | "paused" if i.is_active => continue,
                _ => {}
            }
        }
        if let Some(nd) = needle.as_deref() {
            let hay = format!(
                "{} {} {} {} {} {}",
                i.bot_name,
                i.bot_username,
                i.bot_id.unwrap_or(0),
                owner,
                parent,
                profile.map(|p| format!("{} {}", p.nickname, p.username)).unwrap_or_default()
            )
            .to_ascii_lowercase();
            if !hay.contains(nd) {
                continue;
            }
        }
        rows.push(row);
    }
    let mut out = sub_bot_policy_json(&brand);
    if let Some(obj) = out.as_object_mut() {
        obj.insert("instances".to_string(), Value::Array(rows));
        obj.insert("active_user_window_days".to_string(), json!(7));
    }
    Ok(Json(out))
}

/// 克隆/系统 BOT 的每日增长（7/30 天：活跃用户、搜索任务、曝光、点击），供后台抽屉展示。
pub(super) async fn admin_bot_instance_growth(
    State(st): State<AdminState>,
    Path(username): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let days = q
        .get("days")
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(7)
        .clamp(1, 30);
    let cleaned = username.trim().trim_start_matches('@');
    let growth = st.engine.storage.bot_daily_growth(cleaned, days).await?;
    let brand = sousou_core::brand::brand_for_bot(st.engine.storage.as_ref(), cleaned).await;
    let known = st.config.bot_endpoints.iter().any(|b| b.username.eq_ignore_ascii_case(cleaned))
        || st.engine.storage.get_bot_instance(cleaned).await.ok().flatten().is_some();
    if !known {
        return Err(ApiError::not_found(format!("bot @{cleaned}")));
    }
    Ok(Json(json!({
        "bot_username": cleaned,
        "days": days,
        "brand": brand.name,
        "daily": growth,
    })))
}

pub(super) async fn admin_list_bot_instances(
    State(st): State<AdminState>,
    Query(query): Query<BotInstancesQuery>,
) -> ApiResult {
    let brand = sousou_core::brand::primary_brand(st.engine.storage.as_ref()).await;
    // 活跃用户 = 近 7 天在该 BOT 渠道有搜索任务的去重用户数（搜索任务台账）。
    let active = st
        .engine
        .storage
        .bot_active_user_counts(7)
        .await
        .unwrap_or_default();
    let last_tasks = st
        .engine
        .storage
        .bot_last_activity_times()
        .await
        .unwrap_or_default();
    let last_task_for = |uname: &str| {
        last_tasks
            .get(&uname.trim().trim_start_matches('@').to_ascii_lowercase())
            .copied()
    };
    let instances = st.engine.storage.list_bot_instances().await?;
    let menu_cols = MenuColumns::load(&st, &instances).await;
    // 每行按自己的 BOT 品牌（BOT → 绑定 → 菜单 → 品牌）解析受益人名。
    let mut env_brands: HashMap<String, sousou_core::brand::Brand> = HashMap::new();
    for ep in &st.config.bot_endpoints {
        env_brands.insert(
            norm_bot(&ep.username),
            sousou_core::brand::brand_for_bot(st.engine.storage.as_ref(), &ep.username).await,
        );
    }
    let mut all_rows: Vec<Value> = st
        .config
        .bot_endpoints
        .iter()
        .map(|ep| {
            let row_brand = env_brands
                .get(&norm_bot(&ep.username))
                .unwrap_or(&brand);
            let mut row = env_bot_json(
                ep,
                row_brand,
                bot_active_count(&active, &ep.username),
                last_task_for(&ep.username),
            );
            insert_menu_columns(&mut row, &menu_cols.resolve(None, &ep.username));
            row
        })
        .collect();
    for i in &instances {
        let last_active = match (i.last_seen_at, last_task_for(&i.bot_username)) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        let row_brand = sousou_core::brand::brand_for_bot(st.engine.storage.as_ref(), &i.bot_username).await;
        let mut row = bot_instance_json(
            i,
            &row_brand,
            bot_active_count(&active, &i.bot_username),
            last_active,
        );
        insert_menu_columns(&mut row, &menu_cols.resolve(Some(i), &i.bot_username));
        all_rows.push(row);
    }

    // 选项基于过滤前的全量列表，便于用户切换筛选条件。
    let mut channels: Vec<String> = Vec::new();
    for row in &all_rows {
        if let Some(u) = row.get("bot_username").and_then(Value::as_str) {
            if !u.trim().is_empty()
                && !channels.iter().any(|c| c.eq_ignore_ascii_case(u))
            {
                channels.push(u.to_string());
            }
        }
    }
    let mut beneficiaries: Vec<(String, String)> = Vec::new();
    let has_system = all_rows.iter().any(|r| r.get("owner_tg_uid").is_none_or(Value::is_null));
    if has_system {
        beneficiaries.push(("system".to_string(), brand.name.clone()));
    }
    let mut seen_users = std::collections::HashSet::new();
    for inst in &instances {
        if let Some(uid) = inst.owner_tg_uid {
            if seen_users.insert(uid) {
                beneficiaries.push((format!("user:{uid}"), format!("用户 {uid}")));
            }
        }
    }

    let channel_filter = query
        .channel
        .as_deref()
        .map(|v| v.trim().trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let beneficiary_filter = query
        .beneficiary
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .map(str::to_string);
    let status_filter = query
        .status
        .as_deref()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let needle = query
        .q
        .as_deref()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty());

    // 分页：系统 BOT（env + 系统级 DB）/ 克隆 BOT（用户级 DB）。
    let tab = query
        .tab
        .as_deref()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| v == "system" || v == "clone")
        .unwrap_or_else(|| "all".to_string());
    let source_filter = query.source.as_deref().and_then(|v| v.trim().parse::<i64>().ok());
    let rows: Vec<Value> = all_rows
        .into_iter()
        .filter(|row| {
            if tab == "system" && row.get("kind").and_then(Value::as_str) != Some("system") {
                return false;
            }
            if tab == "clone" && row.get("kind").and_then(Value::as_str) != Some("user") {
                return false;
            }
            if let Some(src) = source_filter {
                if row.get("owner_tg_uid").and_then(Value::as_i64) != Some(src) {
                    return false;
                }
            }
            if let Some(ch) = channel_filter.as_deref() {
                let u = row
                    .get("bot_username")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim_start_matches('@')
                    .to_ascii_lowercase();
                if u != ch {
                    return false;
                }
            }
            if let Some(b) = beneficiary_filter.as_deref() {
                let owner = row.get("owner_tg_uid").and_then(Value::as_i64);
                if b == "system" || b == "brand" {
                    if owner.is_some() {
                        return false;
                    }
                } else if let Some(uid) = b.strip_prefix("user:").and_then(|v| v.parse::<i64>().ok()) {
                    if owner != Some(uid) {
                        return false;
                    }
                } else if b.parse::<i64>().ok() != owner {
                    return false;
                }
            }
            if let Some(stf) = status_filter.as_deref() {
                match stf {
                    "active" if !row.get("is_active").and_then(Value::as_bool).unwrap_or(false) => return false,
                    "inactive" | "paused" if row.get("is_active").and_then(Value::as_bool).unwrap_or(false) => return false,
                    _ => {}
                }
            }
            if let Some(nd) = needle.as_deref() {
                let hay = format!(
                    "{} {} {} {} {}",
                    row.get("bot_name").and_then(Value::as_str).unwrap_or(""),
                    row.get("bot_username").and_then(Value::as_str).unwrap_or(""),
                    row.get("bot_id").and_then(Value::as_i64).unwrap_or(0),
                    row.get("beneficiary").and_then(Value::as_str).unwrap_or(""),
                    row.get("owner_tg_uid").and_then(Value::as_i64).unwrap_or(0),
                )
                .to_ascii_lowercase();
                if !hay.contains(nd) {
                    return false;
                }
            }
            true
        })
        .collect();

    let mut out = sub_bot_policy_json(&brand);
    if let Some(obj) = out.as_object_mut() {
        obj.insert("instances".to_string(), Value::Array(rows));
        obj.insert("channels".to_string(), json!(channels));
        obj.insert("beneficiaries".to_string(), json!(beneficiaries));
        obj.insert("active_user_window_days".to_string(), json!(7));
    }
    Ok(Json(out))
}

/// 后台「添加BOT」：只添加/更新系统级多 BOT，受益人为品牌名。
pub(super) async fn admin_bind_bot_instance(
    State(st): State<AdminState>,
    Json(req): Json<BindBotReq>,
) -> ApiResult {
    let system_usernames: Vec<String> = st
        .config
        .bot_endpoints
        .iter()
        .map(|b| b.username.clone())
        .collect();
    let inst = sousou_bot::admin_api::bind_bot_instance(
        &st.engine,
        sousou_bot::admin_api::BindScope::System,
        &req.token,
        req.name.as_deref(),
        None,
        &system_usernames,
        None,
    )
    .await
    .map_err(bind_error_to_api)?;
    let brand = sousou_core::brand::brand_for_bot(st.engine.storage.as_ref(), &inst.bot_username).await;
    audit(
        &st,
        "bot_instance.bind_system",
        &format!("bot:{}", inst.bot_username),
        json!({ "name": inst.bot_name, "beneficiary": brand.name }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "instance": bot_instance_json(&inst, &brand, 0, None) })))
}

pub(super) async fn admin_rename_bot_instance(
    State(st): State<AdminState>,
    Path(username): Path<String>,
    Json(req): Json<BotNameReq>,
) -> ApiResult {
    let inst = owned_sub_bot(&st, &username, None).await?;
    let updated = rename_sub_bot_instance(&st, &inst, &req.name).await?;
    let brand = sousou_core::brand::brand_for_bot(st.engine.storage.as_ref(), &updated.bot_username).await;
    audit(
        &st,
        "bot_instance.rename",
        &format!("bot:{}", updated.bot_username),
        json!({ "name": updated.bot_name }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "instance": bot_instance_json(&updated, &brand, 0, None) })))
}

pub(super) async fn admin_set_bot_instance_active(
    State(st): State<AdminState>,
    Path(username): Path<String>,
    Json(req): Json<BotActiveReq>,
) -> ApiResult {
    let _ = owned_sub_bot(&st, &username, None).await?;
    let updated = st
        .engine
        .storage
        .set_bot_instance_active(&username, req.active)
        .await?;
    if !updated {
        return Err(ApiError::not_found(format!("bot @{username}")));
    }
    audit(
        &st,
        "bot_instance.active",
        &format!("bot:{username}"),
        json!({ "active": req.active }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "active": req.active })))
}

pub(super) async fn admin_delete_bot_instance(
    State(st): State<AdminState>,
    Path(username): Path<String>,
) -> ApiResult {
    let inst = owned_sub_bot(&st, &username, None).await?;
    let deleted = st.engine.storage.delete_bot_instance(&inst.bot_username).await?;
    if !deleted {
        return Err(ApiError::not_found(format!("bot @{username}")));
    }
    audit(
        &st,
        "bot_instance.delete",
        &format!("bot:{}", inst.bot_username),
        json!({ "owner_tg_uid": inst.owner_tg_uid }),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn admin_sync_bot_instance_profile(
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

// ---- MiniApp「我的 → 我的机器人」：只读列表 + 改名/启停/解绑（Token 绑定只在 Bot 对话内） ----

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

pub async fn webapp_rename_bot(
    headers: HeaderMap,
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

#[derive(Deserialize)]
pub(super) struct BotProfileReq {
    pub name: Option<String>,
    pub short_description: Option<String>,
    pub description: Option<String>,
}

/// Bot 资料页配置（Bot API: setMyName / setMyShortDescription / setMyDescription）。
/// 与未来用户克隆 Bot 共用同一份 `sousou_core::bot_profile::BotProfile` 契约。
pub(super) async fn admin_get_bot_profile(State(st): State<AdminState>) -> ApiResult {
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

pub(super) async fn admin_set_bot_profile(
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
pub(super) async fn admin_bind_bot_menu(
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
