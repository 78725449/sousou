//! Admin menu orchestration API (v3): one menu per system BOT, draft/publish/rollback/preview.
//! Legacy `menu_items` CRUD is retired; `bot_menus` + `bot_menu_revisions` are the only source.

use super::{audit, ApiError, ApiResult};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use sousou_core::*;
use crate::AdminState;

// ============================================================================
// Menu orchestration v3 API (one menu per system BOT, draft/publish/rollback)
// ============================================================================

fn clean_bot_name(raw: &str) -> String {
    raw.trim().trim_start_matches('@').to_ascii_lowercase()
}

async fn system_bot_rows(st: &AdminState) -> Vec<Value> {
    let brand = sousou_bot::brand::load(&st.engine).await;
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for ep in &st.config.bot_endpoints {
        let key = clean_bot_name(&ep.username);
        if key.is_empty() || !seen.insert(key.clone()) {
            continue;
        }
        out.push(json!({
            "username": key,
            "title": format!("@{}", key),
            "name": format!("{} 主机器人", brand.name),
            "is_env": true,
            "active": true,
            "source": "env",
        }));
    }
    if let Ok(instances) = st.engine.storage.list_system_bots().await {
        for inst in instances {
            let key = clean_bot_name(&inst.bot_username);
            if key.is_empty() || !seen.insert(key.clone()) {
                continue;
            }
            out.push(json!({
                "username": key,
                "title": format!("@{}", key),
                "name": if inst.bot_name.trim().is_empty() { format!("@{}", key) } else { inst.bot_name.clone() },
                "is_env": false,
                "active": inst.is_active,
                "source": "db",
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
        Err(ApiError::bad_request(format!(
            "只能编辑系统级 BOT 的菜单，@{} 不在系统 BOT 列表中",
            bot
        )))
    }
}

fn parse_menu_doc(value: &Value) -> std::result::Result<MenuDoc, ApiError> {
    if !value.is_object() {
        return Err(ApiError::bad_request("菜单内容格式不正确，需要是一个对象"));
    }
    serde_json::from_value::<MenuDoc>(value.clone())
        .map_err(|e| ApiError::bad_request(format!("菜单内容格式不正确：{e}")))
}

fn validate_menu_templates(doc: &MenuDoc) -> std::result::Result<(), ApiError> {
    fn check(tpl: &str, template_key: &str, label: &str) -> std::result::Result<(), ApiError> {
        if tpl.trim().is_empty() {
            return Ok(());
        }
        sousou_bot::body_vars::validate_template(tpl, template_key)
            .map_err(|e| ApiError::bad_request(format!("{label}：{e}")))
    }
    check(&doc.root_text, "root", "根欢迎语")?;
    check(&doc.start_hint_text, "start_hint", "输入框提示")?;
    for (pk, page) in &doc.pages {
        let tpl = page.body_template.as_str();
        if tpl.trim().is_empty() {
            continue;
        }
        if pk == ROOT_PAGE_KEY {
            check(tpl, "root", "根欢迎语")?;
        } else if node_key_from_internal_page(pk).is_some() {
            check(tpl, "submenu", "页面正文")?;
        } else if let Some(key) = sousou_bot::body_vars::page_template_key(pk) {
            check(tpl, key, &format!("页面「{}」正文", if page.title.trim().is_empty() { pk.as_str() } else { page.title.as_str() }))?;
        } else {
            return Err(ApiError::bad_request(format!("页面 {pk} 不支持自定义正文模板")));
        }
    }
    Ok(())
}

fn lint_json(doc: &MenuDoc) -> Value {
    json!(lint_menu(doc, &sousou_bot::menu::registry::registry_view()))
}

fn revision_json(rev: &BotMenuRevision) -> Value {
    json!({
        "id": rev.id,
        "version_no": rev.version_no,
        "note": rev.note,
        "created_at": rev.created_at,
        "published_at": rev.published_at,
        "published_by": rev.published_by,
    })
}

async fn follower_count(st: &AdminState, bot: &str) -> i64 {
    st.engine
        .storage
        .list_bot_instances()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|i| {
            i.owner_tg_uid.is_some()
                && i.parent_bot_username
                    .as_deref()
                    .map(|p| p.eq_ignore_ascii_case(bot))
                    .unwrap_or(false)
        })
        .count() as i64
}

pub(super) async fn admin_get_bot_menu(
    State(st): State<AdminState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let bots = system_bot_rows(&st).await;
    let requested = q.get("bot").map(String::as_str).unwrap_or("");
    let selected = if requested.trim().is_empty() {
        bots.first()
            .and_then(|b| b.get("username").and_then(Value::as_str))
            .map(str::to_string)
            .unwrap_or_default()
    } else {
        require_system_bot(&st, requested).await?
    };
    let stored = st.engine.storage.get_bot_menu(&selected).await?;
    let revisions = st.engine.storage.list_bot_menu_revisions(&selected).await.unwrap_or_default();
    let (draft_doc, has_menu, lint) = match &stored {
        Some(menu) if menu.draft_doc.is_object() && !menu.draft_doc.as_object().is_some_and(|m| m.is_empty()) => {
            let lint = match parse_menu_doc(&menu.draft_doc) {
                Ok(doc) => lint_json(&doc),
                Err(e) => json!({ "errors": [{ "code": "parse", "message": e.body.get("error").cloned().unwrap_or(json!("菜单内容格式不正确")) }], "warnings": [] }),
            };
            (menu.draft_doc.clone(), true, lint)
        }
        _ => (Value::Null, false, Value::Null),
    };
    let default_doc = serde_json::to_value(sousou_bot::menu::defaults::default_menu_doc()).unwrap_or_else(|_| json!({}));
    let brand = sousou_bot::brand::load(&st.engine).await;
    let menu_button_text = brand.menu_button_text();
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
        "default_doc": default_doc,
        "schema": sousou_bot::menu::registry::schema_json(),
        "brand": brand,
        "menu_button_text": menu_button_text,
        "lint": lint,
    })))
}

#[derive(Deserialize)]
pub(super) struct BotMenuDraftReq {
    doc: Value,
}

pub(super) async fn admin_save_bot_menu_draft(
    State(st): State<AdminState>,
    Path(bot): Path<String>,
    Json(req): Json<BotMenuDraftReq>,
) -> ApiResult {
    let bot = require_system_bot(&st, &bot).await?;
    let doc = parse_menu_doc(&req.doc)?;
    validate_menu_templates(&doc)?;
    let lint = lint_json(&doc);
    let saved = st
        .engine
        .storage
        .save_bot_menu_draft(&bot, &req.doc, None)
        .await?;
    audit(&st, "bot_menu.draft.save", &format!("bot:{bot}"), json!({ "ok": lint.get("errors").and_then(Value::as_array).map(|a| a.is_empty()).unwrap_or(false) })).await;
    Ok(Json(json!({
        "bot_username": bot,
        "draft_doc": saved.draft_doc,
        "updated_at": saved.updated_at,
        "lint": lint,
    })))
}

#[derive(Deserialize)]
pub(super) struct BotMenuPublishReq {
    #[serde(default)]
    doc: Option<Value>,
    #[serde(default)]
    note: String,
}

pub(super) async fn admin_publish_bot_menu(
    State(st): State<AdminState>,
    Path(bot): Path<String>,
    Json(req): Json<BotMenuPublishReq>,
) -> ApiResult {
    let bot = require_system_bot(&st, &bot).await?;
    let doc_value = match req.doc {
        Some(v) => v,
        None => st
            .engine
            .storage
            .get_bot_menu(&bot)
            .await?
            .map(|m| m.draft_doc)
            .filter(|v| v.is_object() && !v.as_object().is_some_and(|m| m.is_empty()))
            .ok_or_else(|| ApiError::bad_request("还没有可发布的菜单草稿"))?,
    };
    let doc = parse_menu_doc(&doc_value)?;
    validate_menu_templates(&doc)?;
    let report = lint_menu(&doc, &sousou_bot::menu::registry::registry_view());
    if !report.ok() {
        let message = format!("还有 {} 个问题需要先修正，暂时不能发布", report.errors.len());
        return Err(ApiError {
            status: axum::http::StatusCode::BAD_REQUEST,
            body: json!({ "error": message, "lint": report }),
        });
    }
    let rev = st
        .engine
        .storage
        .publish_bot_menu(&bot, &doc_value, None, &req.note)
        .await?;
    audit(&st, "bot_menu.publish", &format!("bot:{bot}"), json!({ "version_no": rev.version_no, "note": rev.note })).await;
    Ok(Json(json!({
        "bot_username": bot,
        "revision": revision_json(&rev),
        "lint": report,
        "followers_count": follower_count(&st, &bot).await,
    })))
}

pub(super) async fn admin_list_bot_menu_revisions(
    State(st): State<AdminState>,
    Path(bot): Path<String>,
) -> ApiResult {
    let bot = require_system_bot(&st, &bot).await?;
    let revisions = st.engine.storage.list_bot_menu_revisions(&bot).await?;
    Ok(Json(json!({
        "bot_username": bot,
        "revisions": revisions.iter().map(revision_json).collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub(super) struct BotMenuRollbackReq {
    version_no: i32,
    #[serde(default)]
    note: String,
}

pub(super) async fn admin_rollback_bot_menu(
    State(st): State<AdminState>,
    Path(bot): Path<String>,
    Json(req): Json<BotMenuRollbackReq>,
) -> ApiResult {
    let bot = require_system_bot(&st, &bot).await?;
    let rev = st
        .engine
        .storage
        .rollback_bot_menu(&bot, req.version_no, None, &req.note)
        .await?;
    audit(&st, "bot_menu.rollback", &format!("bot:{bot}"), json!({ "to_version": req.version_no, "new_version": rev.version_no })).await;
    Ok(Json(json!({
        "bot_username": bot,
        "revision": revision_json(&rev),
        "draft_doc": rev.doc,
    })))
}

pub(super) async fn admin_preview_bot_menu(
    State(st): State<AdminState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let bots = system_bot_rows(&st).await;
    let requested = q.get("bot").map(String::as_str).unwrap_or("");
    let selected = if requested.trim().is_empty() {
        bots.first()
            .and_then(|b| b.get("username").and_then(Value::as_str))
            .map(str::to_string)
            .unwrap_or_else(|| st.config.bot_endpoints.first().map(|b| b.username.clone()).unwrap_or_else(|| "sousou_bot".into()))
    } else {
        clean_bot_name(requested)
    };
    let mode = q.get("mode").map(String::as_str).unwrap_or("draft");
    let uid = q.get("uid").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
    let name = q.get("name").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "超级管理员".into());
    let public_base_url = st.config.public_base_url.clone();
    if let Some(cap) = q.get("capability").map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let args = q.get("args").map(String::as_str).unwrap_or("");
        return match sousou_bot::handlers::preview_capability(
            st.engine.clone(),
            st.payment.clone(),
            &selected,
            public_base_url,
            uid,
            &name,
            cap,
            args,
        )
        .await
        {
            Some(page) => Ok(Json(json!({ "kind": "page", "page": page }))),
            None => Err(ApiError::not_found(format!("capability {cap}"))),
        };
    }
    let node_key = q.get("node_key").map(String::as_str).filter(|s| !s.is_empty());
    let page_key = q.get("page_key").map(String::as_str).filter(|s| !s.is_empty());
    if node_key.is_some() || page_key.is_some() {
        match sousou_bot::handlers::preview_bot_menu_page(
            st.engine.clone(),
            st.payment.clone(),
            &selected,
            public_base_url,
            uid,
            &name,
            mode,
            node_key,
            page_key,
        )
        .await
        {
            Some(page) => Ok(Json(json!({ "kind": "page", "page": page }))),
            None => Err(ApiError::not_found("menu page")),
        }
    } else {
        let root = sousou_bot::handlers::preview_bot_menu_root(
            st.engine.clone(),
            st.payment.clone(),
            &selected,
            public_base_url,
            uid,
            &name,
            mode,
        )
        .await;
        Ok(Json(json!({ "kind": "root", "root": root })))
    }
}
