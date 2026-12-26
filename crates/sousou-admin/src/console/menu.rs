//! Admin menu orchestration API for the v5 MenuDoc contract.
//! Draft/publish/rollback/preview are all validated against the frozen
//! OrchestrationCatalog projected from ActionRegistry + command registry.

use super::{audit, ApiError, ApiResult};
use axum::{extract::{Path, Query, State}, Json};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use crate::AdminState;
use sousou_core::action::OrchestrationCatalog;
use sousou_core::menu::contract::MenuDoc as MenuDocV5;

fn clean_bot_name(raw: &str) -> String {
    raw.trim().trim_start_matches('@').to_ascii_lowercase()
}

async fn system_bot_rows(st: &AdminState) -> Vec<Value> {
    let brand = sousou_core::brand::load_from_storage(st.engine.storage.as_ref()).await;
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for ep in &st.config.bot_endpoints {
        let key = clean_bot_name(&ep.username);
        if key.is_empty() || !seen.insert(key.clone()) { continue; }
        out.push(json!({
            "username": key, "title": format!("@{}", key),
            "name": format!("{} 主机器人", brand.name),
            "is_env": true, "active": true, "source": "env",
        }));
    }
    if let Ok(instances) = st.engine.storage.list_system_bots().await {
        for inst in instances {
            let key = clean_bot_name(&inst.bot_username);
            if key.is_empty() || !seen.insert(key.clone()) { continue; }
            out.push(json!({
                "username": key, "title": format!("@{}", key),
                "name": if inst.bot_name.trim().is_empty() { format!("@{}", key) } else { inst.bot_name.clone() },
                "is_env": false, "active": inst.is_active, "source": "db",
            }));
        }
    }
    out
}

async fn require_system_bot(st: &AdminState, raw: &str) -> std::result::Result<String, ApiError> {
    let bot = clean_bot_name(raw);
    let bots = system_bot_rows(st).await;
    if bots.iter().any(|b| b.get("username").and_then(Value::as_str) == Some(bot.as_str())) {
        Ok(bot)
    } else {
        Err(ApiError::bad_request(format!("只能编辑系统级 BOT 的菜单，@{} 不在系统 BOT 列表中", bot)))
    }
}

fn catalog() -> OrchestrationCatalog {
    sousou_bot::admin_api::feature_catalog(sousou_bot::admin_api::action_registry())
}

fn parse_menu_doc(value: &Value) -> std::result::Result<MenuDocV5, ApiError> {
    if !value.is_object() {
        return Err(ApiError::bad_request("菜单内容格式不正确，需要是一个对象"));
    }
    if value.get("schema_version").and_then(Value::as_u64) != Some(5) {
        return Err(ApiError::bad_request("菜单内容格式不正确：仅接受 schema_version=5 的菜单文档"));
    }
    serde_json::from_value::<MenuDocV5>(value.clone())
        .map_err(|e| ApiError::bad_request(format!("菜单内容格式不正确：{e}")))
}

fn validate_templates(doc: &MenuDocV5) -> std::result::Result<(), ApiError> {
    fn check(tpl: &str, label: &str) -> std::result::Result<(), ApiError> {
        if tpl.trim().is_empty() { return Ok(()); }
        sousou_bot::admin_api::validate_page_template(tpl, "", None)
            .map_err(|e| ApiError::bad_request(format!("{label}：{e}")))
    }
    check(&doc.start_hint_text, "输入框提示")?;
    for (pk, page) in &doc.pages {
        check(&page.body_template, &format!("页面「{}」正文", if page.title.trim().is_empty() { pk.as_str() } else { page.title.as_str() }))?;
    }
    Ok(())
}

fn lint_json(doc: &MenuDocV5) -> Value {
    let issues = doc.validate(&catalog());
    json!({
        "ok": issues.is_empty(),
        "errors": issues.iter().map(|v| json!({
            "code": v.code, "field": v.path, "message": v.message,
        })).collect::<Vec<_>>(),
        "warnings": [],
    })
}

fn revision_json(rev: &sousou_core::BotMenuRevision) -> Value {
    json!({
        "id": rev.id, "version_no": rev.version_no, "note": rev.note,
        "created_at": rev.created_at, "published_at": rev.published_at, "published_by": rev.published_by,
    })
}

async fn follower_count(st: &AdminState, bot: &str) -> i64 {
    st.engine.storage.list_bot_instances().await.unwrap_or_default().into_iter()
        .filter(|i| i.owner_tg_uid.is_some() && i.parent_bot_username.as_deref().map(|p| p.eq_ignore_ascii_case(bot)).unwrap_or(false))
        .count() as i64
}

fn menu_schema_json() -> Value {
    json!({
        "body_vars": { "config": sousou_core::body_vars::config_vars() },
        "input_field_placeholder": sousou_bot::admin_api::INPUT_FIELD_PLACEHOLDER,
    })
}

pub(super) async fn admin_get_bot_menu(
    State(st): State<AdminState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let bots = system_bot_rows(&st).await;
    let requested = q.get("bot").map(String::as_str).unwrap_or("");
    let selected = if requested.trim().is_empty() {
        bots.first().and_then(|b| b.get("username").and_then(Value::as_str)).map(str::to_string)
            .unwrap_or_else(|| st.config.bot_endpoints.first().map(|b| b.username.clone()).unwrap_or_default())
    } else { require_system_bot(&st, requested).await? };
    let stored = st.engine.storage.get_bot_menu(&selected).await?;
    let revisions = st.engine.storage.list_bot_menu_revisions(&selected).await.unwrap_or_default();
    let (draft_doc, has_menu, lint) = match &stored {
        Some(menu) if menu.draft_doc.is_object() && !menu.draft_doc.as_object().is_some_and(|m| m.is_empty()) => {
            if menu.draft_doc.get("schema_version").and_then(Value::as_u64) == Some(5) {
                let lint = match parse_menu_doc(&menu.draft_doc) {
                    Ok(doc) => lint_json(&doc),
                    Err(e) => json!({"ok": false, "errors": [{"code": "parse", "message": e.body.get("error").cloned().unwrap_or(json!("菜单内容格式不正确"))}], "warnings": []}),
                };
                (menu.draft_doc.clone(), true, lint)
            } else {
                (Value::Null, false, json!({"ok": false, "errors": [{"code": "legacy_schema", "message": "检测到旧版菜单，必须通过 v4→v5 迁移后使用"}], "warnings": []}))
            }
        }
        _ => (Value::Null, false, json!({"ok": true, "errors": [], "warnings": []})),
    };
    let brand = sousou_core::brand::load_from_storage(st.engine.storage.as_ref()).await;
    let menu_button_text = brand.menu_button_text();
    let catalog = catalog();
    Ok(Json(json!({
        "system_bots": bots,
        "bot_username": selected,
        "has_menu": has_menu,
        "draft_doc": draft_doc,
        "published_revision_id": stored.as_ref().and_then(|m| m.published_revision_id),
        "published_revision": stored.as_ref().and_then(|m| m.published_revision_no),
        "published_doc": stored.as_ref().and_then(|m| m.published_doc.clone()),
        "revisions": revisions.iter().map(revision_json).collect::<Vec<_>>(),
        "followers_count": follower_count(&st, &selected).await,
        "schema": menu_schema_json(),
        "catalog": catalog,
        "brand": brand,
        "menu_button_text": menu_button_text,
        "lint": lint,
    })))
}

#[derive(Deserialize)]
pub(super) struct BotMenuDraftReq { doc: Value }

pub(super) async fn admin_save_bot_menu_draft(
    State(st): State<AdminState>, Path(bot): Path<String>, Json(req): Json<BotMenuDraftReq>,
) -> ApiResult {
    let bot = require_system_bot(&st, &bot).await?;
    let doc = parse_menu_doc(&req.doc)?;
    validate_templates(&doc)?;
    let lint = lint_json(&doc);
    let normalized = serde_json::to_value(&doc).map_err(|e| ApiError::bad_request(format!("菜单序列化失败：{e}")))?;
    let saved = st.engine.storage.save_bot_menu_draft(&bot, &normalized, None).await?;
    audit(&st, "bot_menu.draft.save", &format!("bot:{bot}"), json!({ "ok": lint.get("ok").and_then(Value::as_bool).unwrap_or(false) })).await;
    Ok(Json(json!({ "bot_username": bot, "draft_doc": saved.draft_doc, "updated_at": saved.updated_at, "lint": lint })))
}

#[derive(Deserialize)]
pub(super) struct BotMenuPublishReq {
    #[serde(default)]
    doc: Option<Value>,
    #[serde(default)]
    note: String,
}

pub(super) async fn admin_publish_bot_menu(
    State(st): State<AdminState>, Path(bot): Path<String>, Json(req): Json<BotMenuPublishReq>,
) -> ApiResult {
    let bot = require_system_bot(&st, &bot).await?;
    let doc_value = match req.doc {
        Some(v) => v,
        None => st.engine.storage.get_bot_menu(&bot).await?
            .map(|m| m.draft_doc)
            .filter(|v| v.is_object() && !v.as_object().is_some_and(|m| m.is_empty()))
            .ok_or_else(|| ApiError::bad_request("还没有可发布的菜单草稿"))?,
    };
    let doc = parse_menu_doc(&doc_value)?;
    validate_templates(&doc)?;
    let report = lint_json(&doc);
    if doc.validate(&catalog()).len() > 0 {
        let message = format!("还有 {} 个问题需要先修正，暂时不能发布", doc.validate(&catalog()).len());
        return Err(ApiError { status: axum::http::StatusCode::BAD_REQUEST, body: json!({ "error": message, "lint": report }) });
    }
    let normalized = serde_json::to_value(&doc).map_err(|e| ApiError::bad_request(format!("菜单序列化失败：{e}")))?;
    let rev = st.engine.storage.publish_bot_menu(&bot, &normalized, None, &req.note).await?;
    audit(&st, "bot_menu.publish", &format!("bot:{bot}"), json!({ "version_no": rev.version_no, "note": rev.note })).await;
    Ok(Json(json!({
        "bot_username": bot, "revision": revision_json(&rev), "lint": report,
        "followers_count": follower_count(&st, &bot).await,
    })))
}

pub(super) async fn admin_list_bot_menu_revisions(
    State(st): State<AdminState>, Path(bot): Path<String>,
) -> ApiResult {
    let bot = require_system_bot(&st, &bot).await?;
    let revisions = st.engine.storage.list_bot_menu_revisions(&bot).await?;
    Ok(Json(json!({ "bot_username": bot, "revisions": revisions.iter().map(revision_json).collect::<Vec<_>>() })))
}

#[derive(Deserialize)]
pub(super) struct BotMenuRollbackReq { version_no: i32, #[serde(default)] note: String }

pub(super) async fn admin_rollback_bot_menu(
    State(st): State<AdminState>, Path(bot): Path<String>, Json(req): Json<BotMenuRollbackReq>,
) -> ApiResult {
    let bot = require_system_bot(&st, &bot).await?;
    let rev = st.engine.storage.rollback_bot_menu(&bot, req.version_no, None, &req.note).await?;
    audit(&st, "bot_menu.rollback", &format!("bot:{bot}"), json!({ "to_version": req.version_no, "new_version": rev.version_no })).await;
    Ok(Json(json!({ "bot_username": bot, "revision": revision_json(&rev), "draft_doc": rev.doc })))
}

pub(super) async fn admin_preview_bot_menu(
    State(st): State<AdminState>, Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let bots = system_bot_rows(&st).await;
    let requested = q.get("bot").map(String::as_str).unwrap_or("");
    let selected = if requested.trim().is_empty() {
        bots.first().and_then(|b| b.get("username").and_then(Value::as_str)).map(str::to_string)
            .unwrap_or_else(|| st.config.bot_endpoints.first().map(|b| b.username.clone()).unwrap_or_else(|| "sousou_bot".into()))
    } else { clean_bot_name(requested) };
    let mode = q.get("mode").map(String::as_str).unwrap_or("draft");
    let uid = q.get("uid").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
    let name = q.get("name").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "超级管理员".into());
    let public_base_url = st.config.public_base_url.clone();
    if let Some(action) = q.get("action").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let args = q.get("args").map(String::as_str).unwrap_or("");
        let page_id = q.get("page_id").or_else(|| q.get("page_key")).map(String::as_str).filter(|s| !s.is_empty());
        let region_key = q.get("region_key").map(String::as_str).filter(|s| !s.is_empty());
        let extra_inputs: std::collections::BTreeMap<String, serde_json::Value> = match q.get("inputs") {
            Some(raw) if !raw.trim().is_empty() => serde_json::from_str(raw)
                .map_err(|e| ApiError::bad_request(format!("inputs 参数无效：{e}")))?,
            _ => std::collections::BTreeMap::new(),
        };
        let outcome = sousou_bot::admin_api::preview_action_outcome(
            st.engine.clone(), st.payment.clone(), &selected, public_base_url, uid, &name,
            mode, action, args, page_id, region_key, &extra_inputs,
        ).await;
        return Ok(Json(json!(outcome)));
    }
    let page_id = q.get("page_id").or_else(|| q.get("page_key")).map(String::as_str).filter(|s| !s.is_empty());
    if let Some(page_id) = page_id {
        let runtime_inputs: std::collections::BTreeMap<String, std::collections::BTreeMap<String, serde_json::Value>> = match q.get("runtime_inputs") {
            Some(raw) if !raw.trim().is_empty() => serde_json::from_str(raw)
                .map_err(|e| ApiError::bad_request(format!("runtime_inputs 参数无效：{e}")))?,
            _ => std::collections::BTreeMap::new(),
        };
        let outcome = sousou_bot::admin_api::preview_bot_menu_page_outcome(
            st.engine.clone(), st.payment.clone(), &selected, public_base_url,
            uid, &name, mode, Some(page_id), &runtime_inputs,
        ).await;
        Ok(Json(json!(outcome)))
    } else {
        let root = sousou_bot::admin_api::preview_bot_menu_root(
            st.engine.clone(), st.payment.clone(), &selected, public_base_url, uid, &name, mode,
        ).await;
        Ok(Json(json!({ "kind": "root", "root": root })))
    }
}
