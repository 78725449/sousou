//! BOT 实例管理：系统 BOT / 克隆 BOT 的列表、绑定、改名、启停、删除与增长统计。
//!
//! API 形状在 `bots_view.rs`，目录/归属解析在 `bots_directory.rs`；资料/命令推送在 `bots_profile.rs`。

use super::{audit, user_profiles_map, ApiError, ApiResult};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use crate::AdminState;

use super::bots_view::{
    bot_active_count, bot_instance_json, env_bot_json, insert_menu_columns, sub_bot_policy_json,
    BindBotReq, BotActiveReq, BotNameReq,
};
use super::bots_directory::{
    main_bot_username, norm_bot, owned_sub_bot, BotInstancesQuery, MenuColumns,
};
use super::bots_profile::{bind_error_to_api, rename_sub_bot_instance};

/// 克隆 BOT 列表（用户克隆 BOT 专属分页）：来源 = owner 用户（含昵称/@username），
/// 渠道 = 克隆 Bot 自身，类型 = 克隆 BOT，人数 = 近 7 天活跃用户，功能状态 = 启用/资料对齐/收益能力/profile mode。
pub async fn admin_list_cloned_bots(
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
    let system_names = menu_cols.system_bots().clone();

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
pub async fn admin_bot_instance_growth(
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

pub async fn admin_list_bot_instances(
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
pub async fn admin_bind_bot_instance(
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

pub async fn admin_rename_bot_instance(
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

pub async fn admin_set_bot_instance_active(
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

pub async fn admin_delete_bot_instance(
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
