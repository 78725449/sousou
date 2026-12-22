//! 收录审核模块：审核队列、人工通过/驳回、全量采集入队。
//! 从 console.rs 按收录审核用例纵切，路由与公开入口继续从 console 导出。

use super::{
    audit, channel_names_map, enqueue_notify, profile_json, review_lifecycle_status,
    user_profiles_map, ApiError, ApiResult,
};
use super::peers::{merge_submission_snapshot, submission_capabilities};
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use sousou_core::*;
use sousou_crawler::SnowballTarget;
use crate::AdminState;

#[derive(Deserialize)]
pub(super) struct AdmissionReviewsQuery {
    pub status: Option<String>,
    pub kind: Option<String>,
    pub category: Option<String>,
    pub channel: Option<String>,
    pub source: Option<String>,
    pub content: Option<String>,
    pub peer: Option<i64>,
    pub q: Option<String>,
    pub limit: Option<usize>,
}

pub(super) async fn admin_list_admission_reviews(
    State(st): State<AdminState>,
    Query(q): Query<AdmissionReviewsQuery>,
) -> ApiResult {
    let status_filter = q
        .status
        .as_deref()
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .filter(|s| !s.is_empty() && s != "all");
    let kind = q.kind.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != "all");
    let limit = q.limit.unwrap_or(200).min(500);
    let needle = q
        .q
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(|v| v.trim_start_matches('@').to_lowercase());
    let channel_filter = q
        .channel
        .as_deref()
        .map(str::trim)
        .map(|v| v.trim_start_matches('@').to_ascii_lowercase())
        .filter(|v| !v.is_empty() && v != "all");
    let source_filter = q
        .source
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .and_then(|v| v.trim_start_matches('@').parse::<i64>().ok());
    let category_filter = q
        .category
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty() && *v != "all")
        .map(str::to_string);
    let peer_filter = q.peer;

    let fetched = st
        .engine
        .storage
        .list_admission_reviews(None, kind, 2000, 0)
        .await?;
    let mut all_channels_set = std::collections::BTreeSet::new();
    let mut all_sources_set = std::collections::BTreeSet::new();
    for r in &fetched {
        let ch = r.source_bot_username.trim().trim_start_matches('@').to_string();
        if !ch.is_empty() {
            all_channels_set.insert(ch);
        }
        if r.submitted_by > 0 {
            all_sources_set.insert(r.submitted_by.to_string());
        }
    }
    let ids_all: Vec<i64> = fetched.iter().map(|r| r.chat_id).collect();
    let peers = st.engine.storage.get_peers_batch(&ids_all).await.unwrap_or_default();
    let peer_categories = st.engine.storage.peer_hot_categories(&ids_all).await.unwrap_or_default();
    let hot_categories = st.engine.storage.list_hot_categories().await.unwrap_or_default();
    let category_map: HashMap<i64, &HotCategory> = hot_categories.iter().map(|c| (c.id, c)).collect();
    let settings_by_username: HashMap<String, GroupSettings> = st
        .engine
        .storage
        .list_group_settings()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|g| {
                let key = g
                    .chat_username
                    .as_deref()
                    .map(|u| u.trim().trim_start_matches('@').to_ascii_lowercase())?;
                Some((key, g))
            })
        .collect();

    let channel_names = channel_names_map(&st).await;
    let source_ids: Vec<i64> = all_sources_set
        .iter()
        .filter_map(|s| s.parse::<i64>().ok())
        .collect();
    let user_profiles = user_profiles_map(&st, &source_ids).await;
    let mut rows: Vec<(AdmissionReview, &'static str)> = Vec::new();
    for review in fetched {
        // 已通过的行退出审核工作台（它们归频道群组管）。
        if review.flow_status == "approved" && status_filter.is_none() {
            continue;
        }
        let peer = peers.get(&review.chat_id);
        let lifecycle = review_lifecycle_status(peer, &review);
        if let Some(pid) = peer_filter {
            if review.chat_id != pid {
                continue;
            }
        }
        if let Some(ch) = channel_filter.as_deref() {
            if review.source_bot_username.trim().trim_start_matches('@').to_ascii_lowercase() != ch {
                continue;
            }
        }
        if let Some(uid) = source_filter {
            if review.submitted_by != uid {
                continue;
            }
        }
        if let Some(stf) = status_filter.as_deref() {
            if lifecycle != stf {
                continue;
            }
        }
        if let Some(cat) = category_filter.as_deref() {
            let peer_category = peer_categories.get(&review.chat_id).and_then(|v| *v);
            if cat == "none" {
                let ok = peer.map(|p| peer_category.is_none() && !p.is_nsfw).unwrap_or(true);
                if !ok {
                    continue;
                }
            } else {
                let selected_id = cat.parse::<i64>().ok();
                let selected_name = selected_id.and_then(|id| category_map.get(&id)).map(|c| c.name.as_str());
                let ok = peer
                    .map(|p| peer_category == selected_id || (p.is_nsfw && selected_name == Some("成人内容")))
                    .unwrap_or(false);
                if !ok {
                    continue;
                }
            }
        }
        if let Some(needle) = needle.as_deref() {
            let prof = user_profiles.get(&review.submitted_by);
            let hay = format!(
                "{} {} {} {} {} {} {}",
                review.chat_title.to_lowercase(),
                review.chat_username.as_deref().map(str::to_lowercase).unwrap_or_default(),
                review.chat_id,
                review.submitted_by,
                review.source_bot_username.to_lowercase(),
                prof.map(|p| p.username.to_lowercase()).unwrap_or_default(),
                prof.map(|p| p.nickname.to_lowercase()).unwrap_or_default(),
            );
            if !hay.contains(needle) {
                continue;
            }
        }
        rows.push((review, lifecycle));
    }
    rows.truncate(limit);
    let now = Utc::now();
    let mut out: Vec<Value> = Vec::with_capacity(rows.len());
    for (review, lifecycle) in rows {
        let peer = peers.get(&review.chat_id);
        let settings = review
            .chat_username
            .as_deref()
            .or_else(|| peer.and_then(|p| p.username.as_deref()))
            .and_then(|u| {
                settings_by_username.get(&u.trim().trim_start_matches('@').to_ascii_lowercase())
            });
        let live_bot_admin = settings.map(|g| g.bot_is_admin).unwrap_or(review.bot_admin);
        let wait_hours = review
            .created_at
            .map(|t| (now - t).num_minutes() as f64 / 60.0)
            .unwrap_or(0.0);
        let mut categories: Vec<Value> = Vec::new();
        let peer_category = peer_categories.get(&review.chat_id).and_then(|v| *v);
        if let Some(cat) = peer_category.and_then(|id| category_map.get(&id)) {
            categories.push(json!({ "id": cat.id, "name": cat.name, "emoji": cat.emoji }));
        }
        if peer.map(|p| p.is_nsfw).unwrap_or(false)
            && !categories.iter().any(|c| c.get("name").and_then(Value::as_str) == Some("成人内容"))
        {
            categories.push(json!({ "id": Value::Null, "name": "成人内容", "emoji": "🔞" }));
        }
        let fallback_snapshot = json!({
            "channel": review.source_bot_username.clone(),
            "source": review.submitted_by,
            "kind": review.kind.clone(),
            "chat_title": review.chat_title.clone(),
            "chat_username": review.chat_username.clone(),
            "member_count": peer.map(|p| p.member_count).unwrap_or(review.member_count),
            "tgcred_score": peer.map(|p| p.tgcred_score).unwrap_or(0.0),
            "quality_score": peer.map(|p| p.quality_score).unwrap_or(0.5),
            "grade": review.tier.clone(),
            "captured_at": now,
        });
        let snapshot = merge_submission_snapshot(&review.snapshot, fallback_snapshot);
        // 初筛依据：规则门禁（snapshot.rule_gate 优先；无则回退 peer_reviews）+ 索引结果。
        let rule_gate = snapshot
            .get("rule_gate")
            .filter(|v| v.is_object())
            .cloned();
        let rule_review = st
            .engine
            .storage
            .get_peer_review(review.chat_id)
            .await
            .ok()
            .flatten();
        let index_counts = {
            let docs = st
                .engine
                .storage
                .list_peer_top_documents(review.chat_id, 10_000)
                .await
                .unwrap_or_default();
            let mut hidden = 0usize;
            let mut by_reason: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
            for d in &docs {
                if !d.is_indexed() {
                    hidden += 1;
                    let key = if d.gate_reason.is_empty() { "hidden".to_string() } else { d.gate_reason.clone() };
                    *by_reason.entry(key).or_insert(0) += 1;
                }
            }
            json!({
                "total": docs.len(),
                "indexed": docs.len().saturating_sub(hidden),
                "hidden": hidden,
                "by_reason": by_reason,
            })
        };
        let mut value = serde_json::to_value(&review).unwrap_or_else(|_| json!({}));
        if let Some(obj) = value.as_object_mut() {
            obj.insert("capabilities".into(), json!(submission_capabilities(settings)));
            obj.insert("rule_review".into(), json!(rule_review));
            let annotations = st
                .engine
                .storage
                .list_annotations("peer", &review.chat_id.to_string())
                .await
                .unwrap_or_default();
            let marks = sousou_algo::badges_from_annotations(&annotations);
            obj.insert("annotations".into(), json!(annotations));
            obj.insert("rule_gate".into(), json!(rule_gate));
            obj.insert("index_counts".into(), index_counts);
            // 初筛依据里的简介 = 抓取时看到的那份（snapshot.about）；
            // 旧记录或用户提交尚未抓取时回退到实体表当前简介。
            let about_text = snapshot
                .get("about")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .or_else(|| peer.map(|p| p.about.trim().to_string()).filter(|s| !s.is_empty()))
                .unwrap_or_default();
            obj.insert("about".into(), json!(about_text));
            obj.insert("online_count".into(), json!(peer.map(|p| p.online_count).unwrap_or(0)));
            obj.insert("avg_views".into(), json!(peer.map(|p| p.avg_views).unwrap_or(0.0)));
            obj.insert("live_bot_admin".into(), json!(live_bot_admin));
            obj.insert("wait_hours".into(), json!(wait_hours));
            obj.insert("grade".into(), json!(review.tier.clone()));
            obj.insert("is_nsfw".into(), json!(peer.map(|p| p.is_nsfw).unwrap_or(false)));
            obj.insert("channel".into(), json!(review.source_bot_username.clone()));
            obj.insert(
                "channel_name".into(),
                json!(channel_names
                    .get(&review.source_bot_username.trim().trim_start_matches('@').to_ascii_lowercase())
                    .cloned()
                    .unwrap_or_default()),
            );
            obj.insert(
                "source_profile".into(),
                json!(if review.submitted_by > 0 {
                    user_profiles.get(&review.submitted_by).map(profile_json)
                } else {
                    None
                }),
            );
            obj.insert("tgcred_score".into(), json!(peer.map(|p| p.tgcred_score)));
            obj.insert("quality_score".into(), json!(peer.map(|p| p.quality_score)));
            obj.insert("categories".into(), json!(categories));
            obj.insert("snapshot".into(), snapshot);
            obj.insert("lifecycle_status".into(), json!(lifecycle));
            obj.insert("impersonation_risk".into(), json!(peer.map(|p| p.impersonation_risk).unwrap_or(false)));
            obj.insert("marks".into(), json!(marks));
        }
        out.push(value);
    }
    Ok(Json(json!({
        "reviews": out,
        "channels": all_channels_set.into_iter().collect::<Vec<_>>(),
        "sources": all_sources_set.into_iter().collect::<Vec<_>>(),
        "categories": hot_categories
            .iter()
            .map(|c| json!({ "id": c.id, "name": c.name, "emoji": c.emoji, "enabled": c.enabled }))
            .collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub(super) struct ReviewAdmissionReq {
    pub approve: bool,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub corrected_kind: Option<String>,
    #[serde(default)]
    pub human_result: Option<Value>,
}

pub(super) async fn admin_review_admission(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(body): Json<ReviewAdmissionReq>,
) -> ApiResult {
    if !body.approve && body.note.trim().is_empty() {
        return Err(ApiError::bad_request("驳回必须填写原因"));
    }
    let review = st
        .engine
        .storage
        .get_admission_review(id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("admission review #{id}")))?;
    if review.flow_status != "pending_review" && review.flow_status != "pending_rating" {
        return Err(ApiError::bad_request("该申请已经处理过"));
    }
    let needs_admin_check = review.origin == "user_submit" || review.origin == "owner_submit";
    if body.approve && needs_admin_check {
        if !review.bot_admin {
            return Err(ApiError::bad_request("机器人不是群组/频道管理员，不能通过收录"));
        }
        if let Some(gs) = st
            .engine
            .storage
            .find_group_settings_by_username(review.chat_username.as_deref().unwrap_or(""))
            .await?
        {
            if !gs.bot_is_admin {
                return Err(ApiError::bad_request("机器人已被取消管理员，不能通过收录"));
            }
        }
    }
    let corrected_kind = body
        .corrected_kind
        .as_deref()
        .map(str::trim)
        .filter(|k| *k == "channel" || *k == "group")
        .map(str::to_string);
    let flow = if body.approve { "approved" } else { "human_rejected" };
    // 人工通过不直接给 F：保留现有评级（通常为空/G），由全量采集完成事件写 F。
    let tier = if body.approve { review.tier.clone() } else { String::new() };
    let human = body.human_result.clone().unwrap_or_else(|| json!({}));
    let mut updated = st
        .engine
        .storage
        .review_admission(id, flow, &tier, body.note.trim(), 0, Some(&human))
        .await?
        .ok_or_else(|| ApiError::not_found(format!("admission review #{id}")))?;
    if let Some(kind) = corrected_kind.clone() {
        if updated.kind != kind {
            updated.kind = kind;
            updated = st.engine.storage.upsert_admission_review(&updated).await?;
        }
    }
    let peer_review = PeerReview {
        peer_id: review.chat_id,
        verdict: if body.approve { "accept" } else { "reject" }.to_string(),
        reason_code: "admin".to_string(),
        source: "admin".to_string(),
        note: body.note.trim().to_string(),
        reviewed_at: Utc::now(),
    };
    let _ = st.engine.storage.record_peer_review(&peer_review).await;
    // 审核结论（AI + 人工）写入统一标注层；徽章 / 策略统一读 active 标注。
    let peer_opt = st.engine.storage.get_peer(review.chat_id).await.ok().flatten();
    let anns = sousou_algo::annotate_peer(peer_opt.as_ref(), Some(&peer_review), Some(&updated));
    if !anns.is_empty() {
        let _ = st.engine.storage.upsert_annotations(&anns).await;
    }
    if body.approve {
        // 人工通过只代表进入全量/群档案采集：不立即写 F、不批量改写单条索引状态、不提前通知；
        // F 由采集完成事件写入并通知提交人（见 scheduler::notify_admission_approved）。
        let mut crawl_username = updated.chat_username.clone();
        if let Some(mut peer) = st.engine.storage.get_peer(review.chat_id).await? {
            if let Some(kind) = corrected_kind.as_deref() {
                peer.peer_type = kind.to_string();
                peer.updated_at = Utc::now();
                let _ = st.engine.storage.upsert_peer(&peer).await;
            }
            if crawl_username.is_none() {
                crawl_username = peer.username.clone();
            }
        }
        if let Some(uname) = crawl_username {
            let target = SnowballTarget::PublicUsername(
                uname.trim().trim_start_matches('@').to_ascii_lowercase(),
            );
            let mut task = target.to_crawl_task("human_approved", 90, None);
            task.stage = "full".to_string();
            let _ = st.engine.storage.enqueue_crawl_task(task).await;
        }
    } else if let Some(mut peer) = st.engine.storage.get_peer(review.chat_id).await? {
        peer.status = PEER_STATUS_HIDDEN.to_string();
        peer.tier = String::new();
        peer.tier_since = None;
        peer.updated_at = Utc::now();
        let _ = st.engine.storage.upsert_peer(&peer).await;
        let _ = st.engine.set_peer_visibility(peer.id, PEER_STATUS_HIDDEN).await;
    }
    // 驳回通知立即回推提交人；通过通知延后到 F（全量/群档案）完成事件，由采集层发送。
    if !body.approve && review.submitted_by > 0 {
        let title = if updated.chat_title.trim().is_empty() {
            updated.chat_username.clone().unwrap_or_else(|| format!("#{}", updated.chat_id))
        } else {
            updated.chat_title.clone()
        };
        enqueue_notify(
            &st,
            review.submitted_by,
            "admission_rejected",
            json!({ "频道名": title, "原因": body.note.trim() }),
            &format!("admission:{id}:rejected"),
        )
        .await;
    }
    audit(
        &st,
        if body.approve { "admission.approve" } else { "admission.reject" },
        &format!("admission:{id}"),
        json!({ "chat_id": review.chat_id, "kind": updated.kind, "tier": updated.tier }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "review": updated })))
}

#[derive(Deserialize)]
pub struct ApplyIndexingReq {
    pub chat_id: i64,
}

/// Miniapp：群主/频道主在确认机器人已是管理员后提交收录申请。
pub async fn apply_group_indexing(
    headers: HeaderMap,
    State(st): State<AdminState>,
    Json(req): Json<ApplyIndexingReq>,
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
    if !gs.bot_is_admin {
        return Err(ApiError::bad_request(
            "请先把机器人拉进群组/频道并设为管理员，再提交收录申请",
        ));
    }
    let username = gs
        .chat_username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::bad_request("频道/群组需要公开用户名才能提交收录"))?;
    let target = format!("@{}", username.trim_start_matches('@'));
    let parsed = SnowballTarget::parse_single(&target)
        .ok_or_else(|| ApiError::bad_request("无法识别的频道/群组用户名"))?;
    let kind = if gs.chat_type.eq_ignore_ascii_case("channel") {
        "channel"
    } else {
        "group"
    };
    // 审核记录以主体规范 ID 为主键（与 TgPeer.id / 文档 peer_id / 采集侧一致）。
    let canonical_peer_id = sousou_core::peer_identity::peer_id_for_username(username);
    if let Some(existing) = st
        .engine
        .storage
        .get_admission_review_by_chat(canonical_peer_id)
        .await?
    {
        if existing.flow_status == "approved" || !existing.tier.is_empty() {
            return Ok(Json(json!({ "ok": true, "status": "approved", "queued": false, "already": true })));
        }
        if existing.flow_status == "pending_review" || existing.flow_status == "pending_rating" {
            return Ok(Json(json!({ "ok": true, "status": "pending_review", "queued": false, "already": true })));
        }
    }
    let peer = st
        .engine
        .storage
        .find_peer_by_username(username)
        .await
        .ok()
        .flatten();
    let members = peer.as_ref().map(|p| p.member_count).unwrap_or(0).max(0);
    let review = st
        .engine
        .storage
        .upsert_admission_review(&AdmissionReview {
            id: 0,
            chat_id: canonical_peer_id,
            chat_username: Some(username.trim_start_matches('@').to_string()),
            chat_title: gs.chat_title.clone(),
            kind: kind.to_string(),
            origin: "user_submit".to_string(),
            submitted_by: uid,
            member_count: members,
            bot_admin: true,
            flow_status: "pending_review".to_string(),
            tier: String::new(),
            tier_since: None,
            review_note: String::new(),
            reviewed_by: None,
            reviewed_at: None,
            created_at: None,
            updated_at: None,
            source_bot_username: st
                .config
                .bot_endpoints
                .first()
                .map(|b| b.username.clone())
                .unwrap_or_default(),
            ai_result: json!({}),
            human_result: json!({}),
            snapshot: json!({
                "channel": st.config.bot_endpoints.first().map(|b| b.username.clone()).unwrap_or_default(),
                "source": uid,
                "kind": kind,
                "chat_title": gs.chat_title.clone(),
                "chat_username": username.trim_start_matches('@'),
                "member_count": members,
                "captured_at": Utc::now(),
            }),
        })
        .await?;
    let queued = st
        .engine
        .storage
        .enqueue_crawl_task(parsed.to_crawl_task("owner_submit", 90, Some(uid)))
        .await
        .unwrap_or(false);
    audit(
        &st,
        "submission.create",
        &format!("chat:{}", gs.chat_id),
        json!({ "kind": kind, "queued": queued, "member_count": members }),
    )
    .await;
    Ok(Json(json!({
        "ok": true,
        "status": review.flow_status,
        "queued": queued,
        "member_count": members,
    })))
}

