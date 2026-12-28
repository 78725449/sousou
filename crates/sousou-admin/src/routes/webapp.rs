//! MiniApp 路由：会话取用户、邀请中心、点赞、结果直开上报、发现页反馈/事件、搜索解释。
//!
//! 全部接口都只认 `webapp_session` / `webapp_actor` 验签后的 `tg_user_id`。

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sousou_core::*;

use crate::WebAppSession;
use crate::{default_bot_username, webapp_session, AdminState};

#[derive(Deserialize)]
pub(crate) struct WebappLikeReq {
    doc_id: String,
    doc_kind: String,
    #[serde(default)]
    traffic_token: Option<String>,
    #[serde(default)]
    task_id: Option<i64>,
}

pub(super) fn webapp_actor(
    session: Option<&WebAppSession>,
    st: &AdminState,
    entry_kind: EntryKind,
) -> ActorContext {
    let uid = session.map(|s| s.uid);
    let bot = session
        .and_then(|s| s.bot_username.clone())
        .or_else(|| default_bot_username(&st.config))
        .unwrap_or_default();
    ActorContext {
        tg_user_id: uid,
        identity_source: if uid.is_some() {
            IdentitySource::TelegramInitData
        } else {
            IdentitySource::Unknown
        },
        bot_id: 0,
        bot_username: bot,
        chat_id: None,
        chat_type: ChatKind::Private,
        entry_kind,
        display_name: String::new(),
    }
}

/// MiniApp 邀请中心：服务端签发 referral token 深链（不在前端拼 inviter uid）。
pub(crate) async fn webapp_invite_link(headers: HeaderMap, State(st): State<AdminState>) -> impl IntoResponse {
    let Some(session) = webapp_session(&headers, &st).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "missing or invalid Telegram initData" })),
        );
    };
    let bot = session
        .bot_username
        .clone()
        .or_else(|| default_bot_username(&st.config))
        .unwrap_or_default();
    let builder = TrafficLinkBuilder::live(
        st.engine.storage.as_ref(),
        0,
        bot,
        st.config.public_base_url.as_deref(),
    );
    match builder
        .referral_deep_link(session.uid, EntryKind::DeepLink)
        .await
    {
        Ok(Some(link)) => (StatusCode::OK, Json(json!({ "link": link }))),
        _ => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": "invite link unavailable" })),
        ),
    }
}

/// MiniApp 搜索结果点赞：写入 `miniapp_like` 语义事件 + 内部排序点击状态（`record_click`），匿名/伪造调用拒绝。
/// 内部 `doc.clicks` 同时承接 Inline 选中/点赞等学习信号，不作为干净的漏斗点击口径。
pub(crate) async fn webapp_like_result(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<WebappLikeReq>,
) -> impl IntoResponse {
    let Some(session) = webapp_session(&headers, &st).await else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "open inside Telegram" })));
    };
    let uid = session.uid;
    let kind = DocKind::from_str_lossy(&body.doc_kind).unwrap_or(DocKind::Video);
    let _ = st.engine.storage.record_click(&body.doc_id, Some(uid), kind).await;
    let actor = webapp_actor(Some(&session), &st, EntryKind::MiniApp);
    let mut trace = TrafficRef::default();
    if let Some(token_str) = body.traffic_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(Some(row)) = st.engine.storage.get_traffic_token(token_str).await {
            if row.is_usable(chrono::Utc::now()) {
                trace = TrafficRef::from_token(&row);
            }
        }
    }
    if !trace.has_trace() {
        if let Some(task_id) = body.task_id {
            if let Ok(Some(task)) = st.engine.storage.get_search_task(task_id).await {
                // X-12: 只认任务归属本人。匿名任务（tg_user_id=None，如匿名 MiniApp 搜索）
                // 不再能被任意用户引用去归因自己的点击。
                if task.tg_user_id == Some(uid) {
                    trace.search_task_id = Some(task.id);
                }
            }
        }
    }
    let event = TrafficEvent::new(TRAFFIC_EVENT_MINAPP_LIKE, &actor, &trace)
        .with_attribution(AttributionLevel::Exact)
        .with_surface("miniapp_like")
        .with_target("doc", body.doc_id.clone(), "");
    let _ = st.engine.storage.record_traffic_events(&[event]).await;
    (StatusCode::OK, Json(json!({ "liked": true })))
}

#[derive(Deserialize)]
pub(crate) struct WebappResultOpenReq {
    doc_id: String,
    #[serde(default)]
    task_id: Option<i64>,
}

/// MiniApp 普通结果直开前上报：只记录客户端 `miniapp_result_open` 可观测事件，不中转、不阻塞直开。
/// 身份必须来自签名 initData；任务必须属于该用户；按 用户+任务+文档 幂等。
pub(crate) async fn webapp_result_open(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<WebappResultOpenReq>,
) -> impl IntoResponse {
    let Some(session) = webapp_session(&headers, &st).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "missing or invalid Telegram initData" })),
        )
            .into_response();
    };
    let doc_id = body.doc_id.trim();
    if doc_id.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "doc_id is required" })),
        )
            .into_response();
    }
    let Some(task_id) = body.task_id.filter(|id| *id > 0) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "task_id is required" })),
        )
            .into_response();
    };
    let task = match st.engine.storage.get_search_task(task_id).await {
        // X-12: 只认任务归属本人（匿名任务不再对任意用户开放）。
        Ok(Some(task)) if task.tg_user_id == Some(session.uid) => task,
        Ok(Some(_)) => {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({ "error": "search task is not owned by this user" })),
            )
                .into_response();
        }
        _ => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "search task not found" })),
            )
                .into_response();
        }
    };
    let doc = match st.engine.storage.get_document(doc_id).await {
        Ok(Some(doc)) => doc,
        _ => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "document not found" })),
            )
                .into_response();
        }
    };
    let actor = webapp_actor(Some(&session), &st, EntryKind::MiniApp);
    let trace = TrafficRef {
        search_task_id: Some(task.id),
        ..Default::default()
    };
    let mut event = TrafficEvent::new(TRAFFIC_EVENT_MINAPP_RESULT_OPEN, &actor, &trace)
        .with_attribution(AttributionLevel::Exact)
        .with_surface("miniapp_result")
        .with_target("doc", doc_id.to_string(), doc.url.clone())
        .with_meta(json!({ "reported_before_open": true }))
        .with_dedupe(format!(
            "miniapp_result_open:{}:{}:{}",
            session.uid, task.id, doc_id
        ));
    event.query_norm = normalize_keyword(&task.keyword);
    let _ = st.engine.storage.record_traffic_events(&[event]).await;
    (
        StatusCode::OK,
        Json(json!({ "ok": true, "doc_id": doc_id, "task_id": task.id })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub(crate) struct WebappDiscoveryFeedbackReq {
    peer_id: i64,
    #[serde(default)]
    action: Option<String>,
}

/// 发现页「不感兴趣」反馈回写：仅验签通过的 MiniApp 用户可写；走统一事件流，不建并行反馈表。
pub(crate) async fn webapp_discovery_feedback(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<WebappDiscoveryFeedbackReq>,
) -> impl IntoResponse {
    let Some(session) = webapp_session(&headers, &st).await else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "missing or invalid Telegram initData" })));
    };
    let action = body.action.as_deref().unwrap_or("not_interested").trim();
    if action != "not_interested" {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "unsupported action" })));
    }
    if body.peer_id == 0 {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "peer_id is required" })));
    }
    let bot = session
        .bot_username
        .clone()
        .or_else(|| default_bot_username(&st.config))
        .unwrap_or_else(|| "unknown".to_string());
    let event = TrafficEvent {
        event_type: TRAFFIC_EVENT_NOT_INTERESTED.to_string(),
        occurred_at: Some(chrono::Utc::now()),
        received_at: Some(chrono::Utc::now()),
        tg_user_id: Some(session.uid),
        identity_source: IdentitySource::TelegramInitData.as_str().to_string(),
        entry_kind: EntryKind::MiniApp.as_str().to_string(),
        surface: "bot_discovery_feedback".to_string(),
        bot_username: bot,
        target_kind: "peer".to_string(),
        target_ref: body.peer_id.to_string(),
        attribution_level: AttributionLevel::Exact.as_str().to_string(),
        ..TrafficEvent::default()
    };
    let _ = st.engine.storage.record_traffic_events(&[event]).await;
    (StatusCode::OK, Json(json!({ "ok": true, "peer_id": body.peer_id, "action": action })))
}

#[derive(Deserialize)]
pub(crate) struct WebappDiscoveryEventReq {
    event: String,
    #[serde(default)]
    target_kind: Option<String>,
    target_ref: String,
    #[serde(default)]
    meta: Option<serde_json::Value>,
}

/// MiniApp 发现页曝光 / 点击回写（仅验签用户；统一并入 traffic_events，不建平行事件库）。
pub(crate) async fn webapp_discovery_event(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<WebappDiscoveryEventReq>,
) -> impl IntoResponse {
    let Some(session) = webapp_session(&headers, &st).await else {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "missing or invalid Telegram initData" })));
    };
    let event_type = match body.event.trim() {
        "served" => TRAFFIC_EVENT_SERVED,
        "impression" => TRAFFIC_EVENT_IMPRESSION,
        "click" => TRAFFIC_EVENT_CLICK,
        _ => return (StatusCode::BAD_REQUEST, Json(json!({ "error": "unsupported event" }))),
    };
    let target_ref = body.target_ref.trim().to_string();
    if target_ref.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "target_ref is required" })));
    }
    let bot = session
        .bot_username
        .clone()
        .or_else(|| default_bot_username(&st.config))
        .unwrap_or_else(|| "unknown".to_string());
    let mut event = TrafficEvent {
        event_type: event_type.to_string(),
        occurred_at: Some(chrono::Utc::now()),
        received_at: Some(chrono::Utc::now()),
        tg_user_id: Some(session.uid),
        identity_source: IdentitySource::TelegramInitData.as_str().to_string(),
        entry_kind: EntryKind::MiniApp.as_str().to_string(),
        surface: "miniapp_discovery".to_string(),
        bot_username: bot,
        target_kind: body.target_kind.unwrap_or_else(|| "keyword".to_string()),
        target_ref: target_ref.clone(),
        attribution_level: AttributionLevel::Exact.as_str().to_string(),
        meta: body.meta.unwrap_or_else(|| json!({})),
        ..TrafficEvent::default()
    };
    if event_type != TRAFFIC_EVENT_CLICK {
        let day = chrono::Utc::now().date_naive();
        event = event.with_dedupe(format!("miniapp:{}:{}:{}:{day}", event_type, session.uid, target_ref));
    }
    let _ = st.engine.storage.record_traffic_events(&[event]).await;
    (StatusCode::OK, Json(json!({ "ok": true, "event": event_type })))
}

#[derive(Deserialize)]
pub struct ExplainReq {
    pub query: String,
    pub category: Option<String>,
    pub video_filter: Option<String>,
    pub bot_profile: Option<String>,
    /// Generic facet map (R-11), e.g. {"video":"long"}.
    pub facets: Option<std::collections::BTreeMap<String, String>>,
    /// Result branch: all | video | group | channel | content | sticker.
    pub branch: Option<String>,
    /// 排序方式：rel（综合，默认）| new（最新）| hot（最热）。
    pub sort: Option<String>,
    /// 服务端签发的版本化翻页游标；首页不传。
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub page_size: Option<usize>,
    /// 是否过滤未成年内容（结果页开关）。
    #[serde(default)]
    pub minor_filter: bool,
    /// Miniapp 仅在新搜索的首个请求传 true；翻页/筛选/切分类不重复计入热搜。
    #[serde(default)]
    pub record_search: Option<bool>,
    /// 已有搜索任务 ID（翻页/筛选回传，用于事件归因与响应回传）。
    #[serde(default)]
    pub task_id: Option<i64>,
}

pub(crate) async fn explain_search(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<ExplainReq>,
) -> impl IntoResponse {
    let profile = match body.bot_profile.as_deref() {
        Some("safe_ios") => BotProfileMode::SafeIos,
        _ => BotProfileMode::FullAccess,
    };
    let session = webapp_session(&headers, &st).await;
    let uid = session.as_ref().map(|s| s.uid);
    // X-11: 匿名（无有效 Telegram initData）调用仍然降级放行，但不计入热搜/搜索日志——
    // 否则任何人都能刷热搜榜与 keywords.sea（写放大 / 榜单污染）。匿名只读不记账。
    let record_search_log = body.record_search.unwrap_or(true) && uid.is_some();
    // 封禁拦截：MiniApp 搜索入口统一闸门（与 Bot 入口共用 user_bans）。
    let banned_reason: Option<String> = match uid {
        Some(uid) => st
            .engine
            .storage
            .get_user_ban(uid)
            .await
            .ok()
            .flatten()
            .map(|b| b.reason),
        None => None,
    };
    if let Some(reason) = banned_reason {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "error": "account banned", "reason": reason })),
        )
            .into_response();
    }
    let session_bot = session
        .as_ref()
        .and_then(|s| s.bot_username.clone())
        .or_else(|| default_bot_username(&st.config));
    let actor = webapp_actor(session.as_ref(), &st, EntryKind::MiniApp);
    let first_search = body.record_search.unwrap_or(true) && !body.query.trim().is_empty();
    let request_task_id = body.task_id;
    let filters = json!({
        "category": body.category.clone(),
        "video_filter": body.video_filter.clone(),
        "facets": body.facets.clone(),
        "branch": body.branch.clone(),
        "sort": body.sort.clone(),
        "minor_filter": body.minor_filter,
        "cursor": body.cursor,
        "page_size": body.page_size,
    });

    let task = if first_search {
        let bot_username = session_bot.clone().unwrap_or_default();
        st.engine
            .storage
            .create_search_task(&SearchTask {
                query_token: String::new(),
                entry_kind: EntryKind::MiniApp.as_str().to_string(),
                traffic_token: None,
                bot_id: 0,
                bot_username,
                chat_id: 0,
                chat_title: "MiniApp".to_string(),
                source_group_id: None,
                tg_user_id: uid,
                user_name: uid.map(|u| format!("uid:{u}")).unwrap_or_default(),
                keyword: body.query.trim().to_string(),
                filters,
                status: "running".to_string(),
                ..Default::default()
            })
            .await
            .ok()
    } else if let Some(tid) = request_task_id {
        match st.engine.storage.get_search_task(tid).await {
            // X-12: 只认任务归属本人。匿名任务（tg_user_id=None，如匿名 MiniApp 搜索）
            // 不再对任意用户开放——否则任何人都能引用别人的匿名任务归因自己的搜索。
            Ok(Some(t)) if t.tg_user_id.is_some() && t.tg_user_id == uid => Some(t),
            _ => None,
        }
    } else {
        None
    };

    // U-9：page_size（MINIAPP_PAGE_SIZE）/ explain / 入口类型 / 身份来源（匿名降级）
    // 由 for_miniapp 统一给出；MiniApp 可显式指定 page_size（clamp 1..=50）。
    let req = SearchRequest {
        category_filter: body.category.as_deref().and_then(DocKind::from_str_lossy),
        video_filter: body
            .video_filter
            .as_deref()
            .map(VideoSubFilter::from_code)
            .unwrap_or(VideoSubFilter::All),
        facets: body.facets.unwrap_or_default(),
        branch_filter: body.branch,
        minor_filter: body.minor_filter,
        sort_mode: SortMode::from_code(body.sort.as_deref().unwrap_or("rel")),
        cursor: body.cursor,
        page_size: body
            .page_size
            .unwrap_or(MINIAPP_PAGE_SIZE)
            .clamp(1, 50),
        record_search_log,
        search_task_id: task.as_ref().map(|t| t.id),
        traffic_token: task.as_ref().and_then(|t| t.traffic_token.clone()),
        ..SearchRequest::for_miniapp(
            body.query.clone(),
            uid,
            profile,
            session_bot.clone().unwrap_or_default(),
        )
    };

    // 第三方搜索只作为采集适配器，不直接进入搜索结果页（当前不做搜索时聚合）。
    let search_result = st.engine.search(req.clone()).await;

    match search_result {
        Ok(resp) => {
            if let Some(t) = &task {
                let _ = st
                    .engine
                    .storage
                    .complete_search_task(
                        t.id,
                        "done",
                        resp.hits.len() as i32,
                        resp.latency_ms as i64,
                        None,
                        "",
                    )
                    .await;
            }
            let mut value = serde_json::to_value(&resp).unwrap_or_else(|_| json!({}));
            let out_task_id = task.as_ref().map(|t| t.id).or(request_task_id);
            if let Some(obj) = value.as_object_mut() {
                if let Some(id) = out_task_id {
                    obj.insert("task_id".to_string(), json!(id));
                }
                let mut tracked_map = serde_json::Map::new();
                if uid.is_some() {
                    let trace = TrafficRef {
                        traffic_token: task.as_ref().and_then(|t| t.traffic_token.clone()),
                        search_task_id: task.as_ref().map(|t| t.id),
                        ..Default::default()
                    };
                    let builder = TrafficLinkBuilder::live(
                        st.engine.storage.as_ref(),
                        0,
                        session_bot.clone().unwrap_or_default(),
                        st.config.public_base_url.as_deref(),
                    );
                    let tracked = sousou_core::search_links::build_search_tracked_links(
                        &resp, &req, &actor, &trace, &builder,
                    )
                    .await;
                    for (order_id, tok) in tracked.ranked_ad_tokens {
                        tracked_map.insert(format!("ad_order:{order_id}"), json!(tok));
                    }
                    for (campaign_id, tok) in tracked.campaign_tokens {
                        tracked_map.insert(format!("ad_campaign:{campaign_id}"), json!(tok));
                    }
                }
                obj.insert("tracked".to_string(), json!(tracked_map));
            }
            (StatusCode::OK, Json(value)).into_response()
        }
        Err(e) => {
            if let Some(t) = &task {
                let _ = st
                    .engine
                    .storage
                    .complete_search_task(t.id, "failed", 0, 0, None, &e.to_string())
                    .await;
            }
            (StatusCode::BAD_REQUEST, Json(json!({ "error": e.to_string() }))).into_response()
        }
    }
}
