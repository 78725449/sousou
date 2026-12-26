//! 用户与通知模板后台模块：用户列表、封禁与通知模板配置。
//! 从 console.rs 按用户/通知用例纵切，路由继续由 console::console_routes 挂载。

use super::{
    audit, channel_names_map, enqueue_notify, profile_json, user_profiles_map, ApiError,
    ApiResult,
};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sousou_core::*;
use crate::AdminState;

#[derive(Deserialize)]
pub(super) struct UsersQuery {
    sort: Option<String>,
    channel: Option<String>,
    status: Option<String>,
    q: Option<String>,
    limit: Option<usize>,
}

#[derive(Default, Serialize)]
pub(super) struct AdminUserRow {
    tg_user_id: i64,
    ad_balance_cents: i64,
    earning_balance_cents: i64,
    total_balance_cents: i64,
    total_recharged_cents: i64,
    total_earned_cents: i64,
    search_count: i64,
    last_search_at: Option<DateTime<Utc>>,
    /// 该用户作为来源/受益人的频道数、群组数、创建的克隆 BOT 数（用户列表 x/x/x）。
    channel_count: usize,
    group_count: usize,
    bot_count: usize,
    ad_count: usize,
    recent_queries: Vec<String>,
    channel: String,
    banned: bool,
    ban_reason: String,
}

pub(super) async fn admin_list_users(
    State(st): State<AdminState>,
    Query(q): Query<UsersQuery>,
) -> ApiResult {
    let limit = q.limit.unwrap_or(200).min(500);
    let sort = q.sort.as_deref().unwrap_or("balance_desc");
    let channel_filter = q
        .channel
        .as_deref()
        .map(str::trim)
        .map(|v| v.trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let status_filter = q
        .status
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|v| !v.is_empty() && v != "all");
    let needle = q
        .q
        .as_deref()
        .map(str::trim)
        .map(|v| v.trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty());

    let wallets = st.engine.storage.list_wallets(2000).await?;
    let search_users = st.engine.storage.list_search_users(1000).await?;
    let ad_orders = st
        .engine
        .storage
        .list_ad_orders(None, None, 2000)
        .await
        .unwrap_or_default();
    let mut users: std::collections::HashMap<i64, AdminUserRow> = std::collections::HashMap::new();
    for w in wallets {
        let row = users.entry(w.tg_user_id).or_default();
        row.tg_user_id = w.tg_user_id;
        row.ad_balance_cents = w.ad_balance_cents;
        row.earning_balance_cents = w.earning_balance_cents;
        row.total_balance_cents = w.ad_balance_cents + w.earning_balance_cents;
        row.total_recharged_cents = w.total_recharged_cents;
        row.total_earned_cents = w.total_earned_cents;
    }
    for (uid, count, last) in search_users {
        let row = users.entry(uid).or_default();
        row.tg_user_id = uid;
        row.search_count = count;
        row.last_search_at = Some(last);
    }
    for order in ad_orders {
        if order.owner_tg_uid > 0 {
            let row = users.entry(order.owner_tg_uid).or_default();
            row.tg_user_id = order.owner_tg_uid;
            row.ad_count += 1;
        }
    }
    // 用户克隆 BOT：哪个用户克隆，哪个用户就是受益人；用户列表显示其创建的 BOT 数。
    for bot in st.engine.storage.list_bot_instances().await.unwrap_or_default() {
        if let Some(uid) = bot.owner_tg_uid.filter(|uid| *uid > 0) {
            let row = users.entry(uid).or_default();
            row.tg_user_id = uid;
            row.bot_count += 1;
        }
    }

    let channels = st
        .engine
        .storage
        .list_user_channels()
        .await
        .unwrap_or_default();
    let bans = st
        .engine
        .storage
        .list_user_bans()
        .await
        .unwrap_or_default();

    // 与频道群组页「来源」筛选同口径：提交人或群主归属即该用户的频道/群组；按频道与群组分开计数。
    let mut source_counts: std::collections::HashMap<i64, (usize, usize)> =
        std::collections::HashMap::new();
    let all_peers = st
        .engine
        .storage
        .search_peers_admin(None, None, 2000, 0)
        .await
        .unwrap_or_default();
    let all_reviews = st
        .engine
        .storage
        .list_admission_reviews(None, None, 5000, 0)
        .await
        .unwrap_or_default();
    let all_settings = st
        .engine
        .storage
        .list_group_settings()
        .await
        .unwrap_or_default();
    let reviews_by_chat: std::collections::HashMap<i64, AdmissionReview> = all_reviews
        .into_iter()
        .map(|r| (r.chat_id, r))
        .collect();
    // 主体 join key 是公开用户名（peer.username ↔ group_settings.chat_username），
    // 不是 Telegram 会话 ID（group_settings.chat_id）。
    let settings_by_username: std::collections::HashMap<String, GroupSettings> = all_settings
        .into_iter()
        .filter_map(|g| {
                let key = g
                    .chat_username
                    .as_deref()
                    .map(|u| u.trim().trim_start_matches('@').to_ascii_lowercase())?;
                Some((key, g))
            })
        .collect();
    for view in all_peers {
        let peer_id = view.peer.id;
        let source = reviews_by_chat
            .get(&peer_id)
            .map(|r| r.submitted_by)
            .filter(|uid| *uid > 0)
            .or_else(|| {
                view.peer
                    .username
                    .as_deref()
                    .and_then(|u| {
                        settings_by_username
                            .get(&u.trim().trim_start_matches('@').to_ascii_lowercase())
                    })
                    .map(|g| g.owner_tg_uid)
                    .filter(|uid| *uid > 0)
            });
        if let Some(uid) = source {
            let counts = source_counts.entry(uid).or_default();
            match view.peer.peer_type.trim().to_ascii_lowercase().as_str() {
                "channel" => counts.0 += 1,
                _ => counts.1 += 1,
            }
        }
    }

    for row in users.values_mut() {
        row.channel = channels.get(&row.tg_user_id).cloned().unwrap_or_default();
        if let Some(ban) = bans
            .iter()
            .find(|b| b.tg_user_id == row.tg_user_id && b.active)
        {
            row.banned = true;
            row.ban_reason = ban.reason.clone();
        }
    }

    let channel_names = channel_names_map(&st).await;
    let user_profiles = user_profiles_map(&st, &users.keys().copied().collect::<Vec<_>>()).await;
    let available_channels: Vec<String> = {
        let mut set = std::collections::BTreeSet::new();
        for row in users.values() {
            let ch = row.channel.trim().trim_start_matches('@').to_string();
            if !ch.is_empty() {
                set.insert(ch);
            }
        }
        set.into_iter().collect()
    };

    let mut rows: Vec<AdminUserRow> = users
        .into_values()
        .filter(|row| {
            if let Some(ch) = channel_filter.as_deref() {
                if row.channel.trim().trim_start_matches('@').to_ascii_lowercase() != ch {
                    return false;
                }
            }
            if let Some(stf) = status_filter.as_deref() {
                match stf {
                    "normal" if row.banned => return false,
                    "banned" if !row.banned => return false,
                    "normal" | "banned" => {}
                    _ => {}
                }
            }
            if let Some(nd) = needle.as_deref() {
                let prof = user_profiles.get(&row.tg_user_id);
                let hay = format!(
                    "{} {} {} {}",
                    row.tg_user_id,
                    row.channel,
                    prof.map(|p| p.username.as_str()).unwrap_or(""),
                    prof.map(|p| p.nickname.as_str()).unwrap_or(""),
                )
                .to_ascii_lowercase();
                if !hay.contains(nd) {
                    return false;
                }
            }
            true
        })
        .collect();
    match sort {
        "balance_asc" => rows.sort_by_key(|r| r.total_balance_cents),
        "recent" => rows.sort_by(|a, b| b.last_search_at.cmp(&a.last_search_at)),
        "searches" => rows.sort_by(|a, b| b.search_count.cmp(&a.search_count)),
        "id" => rows.sort_by_key(|r| r.tg_user_id),
        _ => rows.sort_by(|a, b| b.total_balance_cents.cmp(&a.total_balance_cents)),
    }
    rows.truncate(limit);
    for row in &mut rows {
        row.recent_queries = st
            .engine
            .storage
            .get_user_recent_queries(row.tg_user_id, 8)
            .await
            .unwrap_or_default();
        let (channels, groups) = source_counts
            .get(&row.tg_user_id)
            .copied()
            .unwrap_or((0, 0));
        row.channel_count = channels;
        row.group_count = groups;
    }
    let users = rows
        .into_iter()
        .map(|r| {
            let roles = json!({
                "advertiser": r.ad_count > 0,
                "group_owner": r.channel_count + r.group_count > 0,
                "bot_cloner": r.bot_count > 0,
                "searcher": r.search_count > 0,
            });
            let mut value = serde_json::to_value(&r).unwrap_or_else(|_| json!({}));
            value["roles"] = roles;
            value["status"] = json!(if r.banned { "banned" } else { "normal" });
            value["profile"] = user_profiles
                .get(&r.tg_user_id)
                .map(profile_json)
                .unwrap_or(Value::Null);
            value["channel_name"] = json!(channel_names
                .get(&r.channel.trim().trim_start_matches('@').to_ascii_lowercase())
                .cloned()
                .unwrap_or_default());
            value
        })
        .collect::<Vec<_>>();
    Ok(Json(json!({
        "users": users,
        "sort": sort,
        "channels": available_channels,
    })))
}

#[derive(Deserialize)]
pub(super) struct SetUserBanReq {
    banned: bool,
    #[serde(default)]
    reason: String,
}

pub(super) async fn admin_set_user_ban(
    State(st): State<AdminState>,
    Path(uid): Path<i64>,
    Json(body): Json<SetUserBanReq>,
) -> ApiResult {
    let reason = body.reason.trim().to_string();
    let ban = st
        .engine
        .storage
        .upsert_user_ban(&UserBan {
            tg_user_id: uid,
            active: body.banned,
            reason: reason.clone(),
            banned_by: "admin".to_string(),
            banned_at: None,
            updated_at: None,
        })
        .await?;
    if body.banned {
        enqueue_notify(
            &st,
            uid,
            "user_banned",
            json!({ "原因": reason }),
            &format!("user_ban:{uid}:{}", ban.banned_at.map(|t| t.timestamp()).unwrap_or(0)),
        )
        .await;
    } else {
        enqueue_notify(
            &st,
            uid,
            "user_unbanned",
            json!({}),
            &format!("user_unban:{uid}:{}", ban.updated_at.map(|t| t.timestamp()).unwrap_or(0)),
        )
        .await;
    }
    audit(
        &st,
        if body.banned { "user.ban" } else { "user.unban" },
        &format!("user:{uid}"),
        json!({ "active": ban.active, "reason": reason }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "ban": ban })))
}

/// 频道群组状态 = 全局可见性两态（已索引 / 已隐藏）。


/// 通知层：系统事件触发的主动推送统一入 `bot_jobs`（`job_kind = "notify"`）。
/// 发送 Bot 取主 Bot（env 首个端点）；同一事件用事件身份做 dedupe_key，重复触发只发一次。

/// 通知模板（默认 + 覆盖值）给后台编辑页。
async fn notify_templates_view(st: &AdminState) -> Vec<Value> {
    let overrides = sousou_core::notify_templates::load_overrides(st.engine.storage.as_ref()).await;
    sousou_core::notify_templates::TEMPLATES
        .iter()
        .map(|t| {
            let effective = sousou_core::notify_templates::effective_template(t.key, &overrides);
            json!({
                "key": t.key,
                "label": t.label,
                "description": t.description,
                "default": t.default,
                "effective": effective,
                "overridden": overrides.get(t.key).is_some_and(|v| !v.trim().is_empty()),
                "vars": t.vars,
            })
        })
        .collect()
}

#[derive(Deserialize)]
pub(super) struct NotifyTemplatesReq {
    /// key → 模板文本；空串表示恢复默认。
    #[serde(default)]
    pub templates: std::collections::BTreeMap<String, String>,
}

pub(super) async fn admin_get_notify_templates(State(st): State<AdminState>) -> ApiResult {
    Ok(Json(json!({
        "templates": notify_templates_view(&st).await,
        "brand": sousou_core::brand::load_from_storage(st.engine.storage.as_ref()).await,
    })))
}

pub(super) async fn admin_set_notify_templates(
    State(st): State<AdminState>,
    Json(body): Json<NotifyTemplatesReq>,
) -> ApiResult {
    // 校验：key 必须存在、变量必须合法；空串 = 恢复默认（从覆盖值中移除）。
    let mut merged: std::collections::BTreeMap<String, String> = std::collections::BTreeMap::new();
    for (key, text) in &body.templates {
        let Some(spec) = sousou_core::notify_templates::spec(key) else {
            return Err(ApiError::bad_request(format!("未知通知模板 {key}")));
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().count() > 2000 {
            return Err(ApiError::bad_request(format!("模板 {} 过长（最多 2000 字）", spec.label)));
        }
        sousou_core::notify_templates::validate(key, trimmed).map_err(ApiError::bad_request)?;
        merged.insert(key.clone(), trimmed.to_string());
    }
    st.engine
        .storage
        .put_setting(sousou_core::notify_templates::SETTINGS_KEY, &json!(merged))
        .await?;
    audit(&st, "notify_templates.update", "notify_templates", json!({ "keys": merged.keys().collect::<Vec<_>>() })).await;
    Ok(Json(json!({ "ok": true, "templates": notify_templates_view(&st).await })))
}

