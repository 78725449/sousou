//! 流量令牌路由：`/r/{token}` 统一跳转与 MiniApp 外链打开（记录点击后再 302）。

use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::json;
use sousou_core::*;

use crate::routes::webapp::webapp_actor;
use crate::{webapp_session, AdminState};

/// 统一 traffic token 跳转：记录点击后 302 到签发时保存的服务端目标（不接受客户端 URL）。
/// 私聊/明确单用户令牌按 `token_bound`（无法证明实际点击者）；群聊/来源未知保持 `unknown`。
pub(crate) async fn traffic_redirect(
    State(st): State<AdminState>,
    Path(token): Path<String>,
) -> axum::response::Response {
    let Ok(Some(row)) = st.engine.storage.get_traffic_token(&token).await else {
        return (StatusCode::NOT_FOUND, "link not found").into_response();
    };
    if !row.is_usable(chrono::Utc::now()) {
        return (StatusCode::NOT_FOUND, "link expired").into_response();
    }
    let target = row.target_url.trim().to_string();
    if !(target.starts_with("https://") || target.starts_with("http://")) {
        return (StatusCode::NOT_FOUND, "link target invalid").into_response();
    }
    let (uid, identity, attribution) = if row.entry_kind == "bot_private" && row.creator_tg_uid > 0 {
        (
            Some(row.creator_tg_uid),
            IdentitySource::RedirectToken,
            AttributionLevel::TokenBound,
        )
    } else {
        (None, IdentitySource::Unknown, AttributionLevel::Unknown)
    };
    let actor = ActorContext {
        tg_user_id: uid,
        identity_source: identity,
        bot_id: row.bot_id,
        bot_username: row.bot_username.clone(),
        chat_id: row.source_chat_id,
        chat_type: ChatKind::Unknown,
        entry_kind: row.entry_kind_enum(),
        display_name: String::new(),
    };
    let trace = TrafficRef::from_token(&row);
    // 广告点击与菜单/普通跳转共用 token 表，但事件语义必须分开，不能都混成 click。
    let event_type = if row.purpose_enum() == Some(TrafficPurpose::AdClick) {
        TRAFFIC_EVENT_AD_CLICK
    } else {
        TRAFFIC_EVENT_CLICK
    };
    let mut event = TrafficEvent::new(event_type, &actor, &trace)
        .with_attribution(attribution)
        .with_surface("redirect")
        .with_target(&row.target_kind, row.target_ref.clone(), target.clone())
        .with_meta(json!({
            "purpose": row.purpose,
            "token_owner_uid": row.creator_tg_uid,
            "server_validated": true,
        }));
    // 广告类令牌保留签发时的关键词/名次/场景，供关键词流量快照复用。
    if let Some(placement) = row.meta.get("placement").and_then(|v| v.as_str()) {
        event.placement = placement.to_string();
    }
    if let Some(keyword_norm) = row.meta.get("keyword_norm").and_then(|v| v.as_str()) {
        event.matched_keyword_norm = keyword_norm.to_string();
    }
    if let Some(query_norm) = row.meta.get("query_norm").and_then(|v| v.as_str()) {
        event.query_norm = query_norm.to_string();
    }
    event.rank_position = row
        .meta
        .get("rank")
        .and_then(|v| v.as_i64())
        .map(|v| v as i32);
    let _ = st.engine.storage.record_traffic_events(&[event]).await;
    if row.single_use {
        let _ = st.engine.storage.consume_traffic_token(&row.token).await;
    }
    let mut headers = HeaderMap::new();
    if let Ok(value) = axum::http::HeaderValue::from_str(&target) {
        headers.insert(header::LOCATION, value);
    }
    (StatusCode::FOUND, headers).into_response()
}

#[derive(Deserialize)]
pub(crate) struct OpenTrafficTokenReq {
    token: String,
}

/// MiniApp 外链打开：initData 已验证用户身份；先写统一 click / ad_click 事件并返回服务端目标。
pub(crate) async fn open_traffic_token_webapp(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(body): Json<OpenTrafficTokenReq>,
) -> impl IntoResponse {
    let Some(session) = webapp_session(&headers, &st).await else {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "missing or invalid Telegram initData" })),
        );
    };
    let Ok(Some(row)) = st.engine.storage.get_traffic_token(&body.token).await else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "link not found" })));
    };
    if !row.is_usable(chrono::Utc::now()) {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "link expired" })));
    }
    let target = row.target_url.trim().to_string();
    let webapp_button = row.target_kind == "webapp";
    if !webapp_button && !(target.starts_with("https://") || target.starts_with("http://")) {
        return (StatusCode::CONFLICT, Json(json!({ "error": "link target invalid" })));
    }
    if row.single_use {
        let Ok(Some(_)) = st.engine.storage.consume_traffic_token(&row.token).await else {
            return (StatusCode::NOT_FOUND, Json(json!({ "error": "link already used" })));
        };
    }
    let actor = webapp_actor(Some(&session), &st, EntryKind::MiniApp);
    let trace = TrafficRef::from_token(&row);
    let surface = if webapp_button { "miniapp_webapp_button" } else { "miniapp_open" };
    let event_type = if row.purpose_enum() == Some(TrafficPurpose::AdClick) {
        TRAFFIC_EVENT_AD_CLICK
    } else {
        TRAFFIC_EVENT_CLICK
    };
    let event = TrafficEvent::new(event_type, &actor, &trace)
        .with_attribution(AttributionLevel::Exact)
        .with_surface(surface)
        .with_target(&row.target_kind, row.target_ref.clone(), target.clone())
        .with_meta(json!({
            "purpose": row.purpose,
            "token_owner_uid": row.creator_tg_uid,
        }));
    let _ = st.engine.storage.record_traffic_events(&[event]).await;
    if webapp_button {
        (StatusCode::OK, Json(json!({ "ok": true, "url": "" })))
    } else {
        (StatusCode::OK, Json(json!({ "url": target })))
    }
}
