//! MiniApp / 群管与查询任务模块：用户态、偏好、群管开关与搜索任务回查。
//! 从 console.rs 按 MiniApp 用例纵切，公开路由继续从 console 导出。

use super::{clamp_limit, ApiError, ApiResult};
use super::bots_directory::owned_sub_bot;
use super::bots_profile::rename_sub_bot_instance;
use super::bots_view::{bot_instance_json, sub_bot_policy_json, BotActiveReq, BotNameReq};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use sousou_core::*;
use crate::AdminState;

// ---------------------------------------------------------------------------
// 我的群频道（Mini App 群管页）：只返回签名 initData 对应用户绑定的群组/频道
// ---------------------------------------------------------------------------

pub async fn webapp_growth(
    headers: HeaderMap,
    State(st): State<AdminState>,
) -> ApiResult {
    let session = crate::webapp_session(&headers, &st).await;
    let bot_username = session
        .as_ref()
        .and_then(|s| s.bot_username.clone())
        .or_else(|| crate::default_bot_username(&st.config));
    let Some(uid) = session.map(|s| s.uid) else {
        return Ok(Json(json!({
            "authenticated": false,
            "bot_username": bot_username,
            "groups": [],
            "summary": null,
        })));
    };
    let data = sousou_core::queries::owner_growth(st.engine.storage.as_ref(), uid).await;
    Ok(Json(json!({
        "authenticated": true,
        "bot_username": bot_username,
        "groups": data.chats,
        "summary": data.summary,
    })))
}

/// MiniApp「我的」页：账户总资产 + 订单 + 增长概要，一次返回。
#[derive(Deserialize)]
pub struct WebappPreferenceReq {
    #[serde(default)]
    pub city: Option<String>,
    #[serde(default)]
    pub domains: Option<Vec<String>>,
    #[serde(default)]
    pub content_types: Option<Vec<String>>,
    #[serde(default)]
    pub languages: Option<Vec<String>>,
    #[serde(default)]
    pub digest_subscribed: Option<bool>,
    #[serde(default)]
    pub notifications_enabled: Option<bool>,
    #[serde(default)]
    pub clear: Option<bool>,
}

fn webapp_unauthorized() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "missing or invalid Telegram initData",
    )
}

/// MiniApp（initData 验签通过）：读取显式偏好。
pub async fn webapp_get_preferences(
    headers: HeaderMap,
    State(st): State<AdminState>,
) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(webapp_unauthorized());
    };
    let preference = st
        .engine
        .storage
        .get_user_preference(session.uid)
        .await?
        .unwrap_or_else(|| UserPreference {
            tg_user_id: session.uid,
            ..Default::default()
        });
    Ok(Json(json!({ "preference": preference })))
}

/// MiniApp（initData 验签通过）：编辑/清空显式偏好（城市/领域/内容类型/语言/日报订阅）。
pub async fn webapp_put_preferences(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<WebappPreferenceReq>,
) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(webapp_unauthorized());
    };
    let uid = session.uid;
    if body.clear.unwrap_or(false) {
        st.engine.storage.clear_user_preference(uid).await?;
        return Ok(Json(json!({
            "ok": true,
            "cleared": true,
            "preference": UserPreference { tg_user_id: uid, ..Default::default() },
        })));
    }
    let mut pref = st
        .engine
        .storage
        .get_user_preference(uid)
        .await?
        .unwrap_or_else(|| UserPreference {
            tg_user_id: uid,
            ..Default::default()
        });
    pref.tg_user_id = uid;
    if let Some(city) = body.city {
        pref.city = city;
    }
    if let Some(domains) = body.domains {
        pref.domains = domains;
    }
    if let Some(content_types) = body.content_types {
        pref.content_types = content_types;
    }
    if let Some(languages) = body.languages {
        pref.languages = languages;
    }
    if let Some(subscribed) = body.digest_subscribed {
        pref.digest_subscribed = subscribed;
    }
    if let Some(enabled) = body.notifications_enabled {
        pref.notifications_enabled = enabled;
    }
    pref.updated_at = None;
    let saved = st
        .engine
        .storage
        .upsert_user_preference(&normalize_user_preference(pref))
        .await?;
    Ok(Json(json!({ "ok": true, "preference": saved })))
}

/// MiniApp（initData 验签通过）：显式偏好 + 行为推断画像 + 已看基础（读时聚合）。
pub async fn webapp_behavior(
    headers: HeaderMap,
    State(st): State<AdminState>,
) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(webapp_unauthorized());
    };
    let uid = session.uid;
    let preference = st
        .engine
        .storage
        .get_user_preference(uid)
        .await?
        .unwrap_or_else(|| UserPreference {
            tg_user_id: uid,
            ..Default::default()
        });
    let profile =
        sousou_core::load_user_behavior_profile(st.engine.storage.as_ref(), uid, 30, 14.0).await;
    let seen = sousou_core::load_user_seen_state(st.engine.storage.as_ref(), uid, 30).await;
    Ok(Json(json!({
        "preference": preference,
        "profile": profile,
        "seen": seen,
    })))
}

pub async fn webapp_me(
    headers: HeaderMap,
    State(st): State<AdminState>,
) -> ApiResult {
    let Some(session) = crate::webapp_session(&headers, &st).await else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let uid = session.uid;
    let wallet = st.engine.storage.get_wallet(uid).await?;
    let orders: Vec<serde_json::Value> = st
        .engine
        .storage
        .list_payment_orders_for_user(uid, 10)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|o| {
            json!({
                "order_id": o.order_id,
                "amount_cents": o.amount_cents,
                "paid_cents": o.paid_cents,
                "status": o.status,
                "created_at": o.created_at,
                "paid_at": o.paid_at,
                "payment_url": if o.status == "pending" || o.status == "created" { o.payment_url } else { None },
            })
        })
        .collect();
    let provider = st.payment.as_ref().map(|payment| {
        json!({
            "provider": payment.provider().id(),
            "name": payment.provider().display_name(),
            "currency": payment.provider().currency(),
            "token": payment.provider().token(),
            "network": payment.provider().network(),
            "min_cents": payment.settings().min_cents,
            "max_cents": payment.settings().max_cents,
        })
    });
    let growth = sousou_core::queries::owner_growth(st.engine.storage.as_ref(), uid).await;
    let bot_username = session
        .bot_username
        .clone()
        .or_else(|| crate::default_bot_username(&st.config));
    Ok(Json(json!({
        "authenticated": true,
        "bot_username": bot_username,
        "wallet": wallet,
        "orders": orders,
        "provider": provider,
        "summary": growth.summary,
    })))
}
#[derive(Deserialize)]
pub struct GroupSecurityPolicyReq {
    pub chat_id: i64,
    pub strategy: String,
}

/// 通过 Miniapp 为群组应用一键安全/增长策略（仅群主本人可操作）。
pub async fn set_group_security_policy(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(req): Json<GroupSecurityPolicyReq>,
) -> ApiResult {
    let Some(uid) = crate::webapp_session(&headers, &st).await.map(|s| s.uid) else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let Some(mut gs) = st.engine.storage.get_group_settings(req.chat_id).await? else {
        return Err(ApiError::not_found(format!("chat {}", req.chat_id)));
    };
    if gs.owner_tg_uid != uid {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "not the owner of this chat"));
    }
    if gs.chat_type.eq_ignore_ascii_case("channel") {
        return Err(ApiError::bad_request("security policies are only for groups"));
    }
    let strategy = req.strategy.trim().to_ascii_lowercase();
    let default_words: Vec<String> = vec![
        "加微信".into(),
        "加QQ".into(),
        "刷单".into(),
        "兼职".into(),
        "博彩".into(),
        "色情".into(),
        "代开发票".into(),
        "贷款".into(),
        "返利".into(),
        "USDT".into(),
        "空投".into(),
        "免费领取".into(),
    ];
    let modules = match strategy.as_str() {
        "robust" => {
            gs.safe_mode = true;
            gs.captcha_enabled = true;
            if gs.shield_words.len() < 12 {
                gs.shield_words = default_words.clone();
            }
            json!({
                "safe_governance": true,
                "join_management": true,
                "welcome": false,
                "quick_menu": false,
                "keyword_reply": false,
                "timed_message": false,
                "points_checkin": false,
                "lottery": false,
                "search_earnings": false,
                "index_promotion": false,
                "stats": false,
                "permissions": false,
                "profile": false,
                "basic_anti_spam": true,
                "channel_alias_cleanup": true,
                "join_verification": true,
                "new_member_restriction": true,
                "shield_words": 12,
                "link_cleanup": false,
                "forward_cleanup": false,
                "anti_flood": false,
            })
        }
        "strict" => {
            gs.safe_mode = true;
            gs.captcha_enabled = true;
            if gs.shield_words.len() < 12 {
                gs.shield_words = default_words.clone();
            }
            json!({
                "safe_governance": true,
                "join_management": true,
                "welcome": false,
                "quick_menu": false,
                "keyword_reply": false,
                "timed_message": false,
                "points_checkin": false,
                "lottery": false,
                "search_earnings": false,
                "index_promotion": false,
                "stats": false,
                "permissions": false,
                "profile": false,
                "basic_anti_spam": true,
                "channel_alias_cleanup": true,
                "join_verification": true,
                "new_member_restriction": true,
                "shield_words": 12,
                "link_cleanup": true,
                "forward_cleanup": true,
                "anti_flood": true,
            })
        }
        "growth" => {
            if gs.welcome_config.is_none() {
                gs.welcome_config = Some(json!({
                    "text": "欢迎加入本群！请先阅读群规，友好交流。",
                    "delete_after_secs": 60
                }));
            }
            if gs.auto_delete_secs == 0 {
                gs.auto_delete_secs = 60;
            }
            json!({
                "safe_governance": false,
                "join_management": false,
                "welcome": true,
                "quick_menu": false,
                "keyword_reply": false,
                "timed_message": false,
                "points_checkin": true,
                "lottery": true,
                "search_earnings": false,
                "index_promotion": false,
                "stats": false,
                "permissions": false,
                "profile": false,
                "basic_anti_spam": false,
                "channel_alias_cleanup": false,
                "join_verification": false,
                "new_member_restriction": false,
                "shield_words": gs.shield_words.len(),
                "link_cleanup": false,
                "forward_cleanup": false,
                "anti_flood": false,
                "welcome_auto_delete_secs": 60,
                "checkin_points": true,
                "speak_points": true,
                "invite_points": true,
                "service_msg_cleanup": true,
                "public_index": false,
                "self_recommend": false,
                "mutual_push": false,
            })
        }
        other => return Err(ApiError::bad_request(format!("unknown strategy: {other}"))),
    };
    st.engine.storage.upsert_group_settings(&gs).await?;
    let key = format!("group_security:{}", gs.chat_id);
    let payload = json!({ "strategy": strategy, "modules": modules });
    st.engine.storage.put_setting(&key, &payload).await?;
    Ok(Json(json!({ "ok": true, "chat_id": gs.chat_id, "strategy": strategy, "modules": modules })))
}

#[derive(Deserialize)]
pub struct GroupGrowthToggleReq {
    pub chat_id: i64,
    pub key: String,
    pub value: bool,
}

/// 切换群/频道的增长开关（自动自荐 / 互推），仅群主本人可操作。
pub async fn toggle_group_growth(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(req): Json<GroupGrowthToggleReq>,
) -> ApiResult {
    let Some(uid) = crate::webapp_session(&headers, &st).await.map(|s| s.uid) else {
        return Err(ApiError::new(
            StatusCode::UNAUTHORIZED,
            "missing or invalid Telegram initData",
        ));
    };
    let Some(gs) = st.engine.storage.get_group_settings(req.chat_id).await? else {
        return Err(ApiError::not_found(format!("chat {}", req.chat_id)));
    };
    if gs.owner_tg_uid != uid {
        return Err(ApiError::new(StatusCode::FORBIDDEN, "not the owner of this chat"));
    }
    let key = req.key.trim().to_ascii_lowercase();
    if key != "self_recommend" && key != "mutual_push" {
        return Err(ApiError::bad_request(format!("unknown growth key: {key}")));
    }
    let setting_key = format!("group_growth:{}", gs.chat_id);
    let mut cur = st
        .engine
        .storage
        .get_setting(&setting_key)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| json!({}));
    if !cur.is_object() {
        cur = json!({});
    }
    cur[key.as_str()] = json!(req.value);
    st.engine.storage.put_setting(&setting_key, &cur).await?;
    Ok(Json(json!({ "ok": true, "chat_id": gs.chat_id, "key": key, "value": req.value, "growth": cur })))
}

#[derive(Deserialize)]
pub(super) struct SearchTasksQuery {
    pub status: Option<String>,
    pub source: Option<String>,
    pub q: Option<String>,
    pub limit: Option<usize>,
}

pub(super) async fn admin_list_search_tasks(
    State(st): State<AdminState>,
    Query(q): Query<SearchTasksQuery>,
) -> ApiResult {
    let status = q
        .status
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all");
    let source = q
        .source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all");
    let needle = q.q.as_deref().map(str::trim).filter(|s| !s.is_empty());
    let limit = clamp_limit(q.limit, 200, 1000);
    let tasks = st
        .engine
        .storage
        .list_search_tasks(status, source, needle, limit)
        .await?;
    Ok(Json(json!({ "tasks": tasks })))
}

pub(super) async fn admin_search_task_events(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
) -> ApiResult {
    let Some(task) = st.engine.storage.get_search_task(id).await? else {
        return Err(ApiError::not_found(format!("search task #{id}")));
    };
    let events = st.engine.storage.list_search_task_events(id, 500).await?;
    Ok(Json(json!({ "task": task, "events": events })))
}

// ---------------------------------------------------------------------------
// MiniApp「我的 → 我的机器人」：只读列表 + 改名/启停/解绑（Token 绑定只在 Bot 对话内）
// ---------------------------------------------------------------------------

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
