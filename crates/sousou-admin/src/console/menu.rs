//! Admin menu orchestration API for the v5 MenuDoc contract (菜单 = 品牌).
//!
//! 一个菜单 = 一个品牌：`menus` 表是唯一事实源，`brand_name` 既是菜单名也是
//! 选择器显示名与 `{品牌}` 展开值。草稿/发布/回滚/预览都按 OrchestrationCatalog
//! （由 ActionRegistry + 命令注册表投影）校验。系统 BOT 通过
//! `bot_menu_bindings` 绑定菜单（见 `console::bots::admin_bind_bot_menu`）。

use super::{audit, ApiError, ApiResult};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use crate::AdminState;
use sousou_core::action::OrchestrationCatalog;
use sousou_core::models::BotInstance;
use sousou_core::menu::contract::MenuDoc as MenuDocV5;

/// 菜单行的列表投影（`GET /api/admin/menus` 与各处 `menu` 字段统一用这一形状）。
fn menu_row_json(menu: &sousou_core::menu::Menu) -> Value {
    json!({
        "id": menu.id,
        "brand_name": menu.brand_name,
        "official_channel": menu.official_channel,
        "menu_button": menu.menu_button,
        "has_menu": has_menu_doc(&menu.draft_doc),
        "published_revision": menu.published_revision_no,
        "updated_at": menu.updated_at,
    })
}

/// 草稿是否算「有菜单」：非空对象即算（v5 也要求 object）。
fn has_menu_doc(doc: &Value) -> bool {
    doc.is_object() && !doc.as_object().is_some_and(|m| m.is_empty())
}

fn clean_bot_name(raw: &str) -> String {
    raw.trim().trim_start_matches('@').to_ascii_lowercase()
}

/// 系统 BOT（env + DB 系统实例）用户名集合；克隆 BOT 的 `owner_tg_uid` 是 Some。
fn system_bot_usernames(st: &AdminState, instances: &[BotInstance]) -> BTreeSet<String> {
    st.config
        .bot_endpoints
        .iter()
        .map(|b| clean_bot_name(&b.username))
        .chain(
            instances
                .iter()
                .filter(|i| i.owner_tg_uid.is_none())
                .map(|i| clean_bot_name(&i.bot_username)),
        )
        .filter(|u| !u.is_empty())
        .collect()
}

/// 当前菜单的绑定/受影响 BOT：
///
/// - `bound_bots` = 直接绑定该菜单的系统 BOT（env + DB）；
/// - `affected_bots` = `bound_bots` + 父 BOT 落在 `bound_bots` 里的克隆 BOT。
///
/// 两者都按用户名排序去重。
async fn bound_and_affected_bots(st: &AdminState, menu_id: i64) -> (Vec<String>, Vec<String>) {
    let instances = st.engine.storage.list_bot_instances().await.unwrap_or_default();
    let systems = system_bot_usernames(st, &instances);

    let mut bound: BTreeSet<String> = BTreeSet::new();
    for username in &systems {
        if st.engine.storage.get_bot_menu_binding(username).await.ok().flatten() == Some(menu_id) {
            bound.insert(username.clone());
        }
    }

    let mut affected: BTreeSet<String> = bound.clone();
    for inst in &instances {
        // 克隆 BOT = `parent_bot_username` 指向已绑定 BOT 的实例（含 DB 用户克隆）。
        let username = clean_bot_name(&inst.bot_username);
        let parent = inst
            .parent_bot_username
            .as_deref()
            .map(clean_bot_name)
            .unwrap_or_default();
        if !parent.is_empty() && parent != username && bound.contains(&parent) {
            affected.insert(username);
        }
    }
    (
        bound.into_iter().collect(),
        affected.into_iter().collect(),
    )
}

fn catalog() -> OrchestrationCatalog {
    sousou_bot::admin_api::feature_catalog(sousou_bot::admin_api::action_registry())
}

fn parse_menu_doc(value: &Value) -> std::result::Result<MenuDocV5, ApiError> {
    if !value.is_object() {
        return Err(ApiError::bad_request("菜单内容格式不正确，需要是一个对象"));
    }
    if value.get("schema_version").and_then(Value::as_u64) != Some(5) {
        return Err(ApiError::bad_request(
            "菜单内容格式不正确：仅接受 schema_version=5 的菜单文档",
        ));
    }
    serde_json::from_value::<MenuDocV5>(value.clone())
        .map_err(|e| ApiError::bad_request(format!("菜单内容格式不正确：{e}")))
}

fn validate_templates(doc: &MenuDocV5) -> std::result::Result<(), ApiError> {
    fn check(tpl: &str, label: &str) -> std::result::Result<(), ApiError> {
        if tpl.trim().is_empty() {
            return Ok(());
        }
        sousou_bot::admin_api::validate_page_template(tpl, "", None)
            .map_err(|e| ApiError::bad_request(format!("{label}：{e}")))
    }
    check(&doc.start_hint_text, "输入框提示")?;
    for (pk, page) in &doc.pages {
        check(
            &page.body_template,
            &format!(
                "页面「{}」正文",
                if page.title.trim().is_empty() { pk.as_str() } else { page.title.as_str() }
            ),
        )?;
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

fn revision_json(rev: &sousou_core::menu::MenuRevision) -> Value {
    json!({
        "id": rev.id, "menu_id": rev.menu_id, "version_no": rev.version_no, "note": rev.note,
        "created_at": rev.created_at, "published_at": rev.published_at, "published_by": rev.published_by,
    })
}

fn menu_schema_json() -> Value {
    json!({
        // 品牌只剩 name / official_channel / menu_button 三个配置变量（§1）。
        "body_vars": { "config": sousou_core::body_vars::config_vars() },
        "input_field_placeholder": sousou_bot::admin_api::INPUT_FIELD_PLACEHOLDER,
    })
}

/// `POST /api/admin/menus`：新建菜单（= 新品牌）。
#[derive(Deserialize)]
pub(super) struct MenuCreateReq {
    pub brand_name: String,
    #[serde(default)]
    pub official_channel: Option<String>,
    #[serde(default)]
    pub menu_button: Option<String>,
}

/// `GET /api/admin/menus`：全部菜单（id ASC 由存储保证）+ 主品牌。
pub(super) async fn admin_list_menus(State(st): State<AdminState>) -> ApiResult {
    let menus = st.engine.storage.list_menus().await?;
    let brand = sousou_core::brand::primary_brand(st.engine.storage.as_ref()).await;
    Ok(Json(json!({
        "menus": menus.iter().map(menu_row_json).collect::<Vec<_>>(),
        "brand": brand,
    })))
}

/// `POST /api/admin/menus` → `{ok, menu}`。
pub(super) async fn admin_create_menu(
    State(st): State<AdminState>,
    Json(req): Json<MenuCreateReq>,
) -> ApiResult {
    let name = req.brand_name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::bad_request("品牌名不能为空"));
    }
    let existing = st.engine.storage.list_menus().await?;
    if existing.iter().any(|m| m.brand_name.trim() == name) {
        return Err(ApiError::bad_request("品牌名已存在"));
    }
    let menu = st
        .engine
        .storage
        .create_menu(
            &name,
            &req.official_channel.unwrap_or_default(),
            &req.menu_button.unwrap_or_default(),
            None,
        )
        .await?;
    audit(
        &st,
        "menu.create",
        &format!("menu:{}", menu.id),
        json!({
            "brand_name": menu.brand_name,
            "official_channel": menu.official_channel,
            "menu_button": menu.menu_button,
        }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "menu": menu_row_json(&menu) })))
}

/// `GET /api/admin/menus/{id}`：编辑页完整快照。
pub(super) async fn admin_get_menu(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
) -> ApiResult {
    let menu = st
        .engine
        .storage
        .get_menu(id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("menu {id}")))?;
    let revisions = st.engine.storage.list_menu_revisions(id).await.unwrap_or_default();
    let (bound_bots, affected_bots) = bound_and_affected_bots(&st, id).await;
    let outline = menu.draft_doc.clone();
    let (draft_doc, has_menu, lint) = if has_menu_doc(&outline) {
        if outline.get("schema_version").and_then(Value::as_u64) == Some(5) {
            let lint = match parse_menu_doc(&outline) {
                Ok(doc) => lint_json(&doc),
                Err(e) => json!({
                    "ok": false,
                    "errors": [{
                        "code": "parse",
                        "message": e.body.get("error").cloned().unwrap_or(json!("菜单内容格式不正确")),
                    }],
                    "warnings": [],
                }),
            };
            (outline, true, lint)
        } else {
            (
                Value::Null,
                false,
                json!({
                    "ok": false,
                    "errors": [{"code": "legacy_schema", "message": "检测到旧版菜单，必须通过 v4→v5 迁移后使用"}],
                    "warnings": [],
                }),
            )
        }
    } else {
        (Value::Null, false, json!({ "ok": true, "errors": [], "warnings": [] }))
    };
    let brand = menu.brand();
    let menu_button_text = brand.menu_button_text();
    Ok(Json(json!({
        "menu": menu_row_json(&menu),
        "has_menu": has_menu,
        "draft_doc": draft_doc,
        "published_revision_id": menu.published_revision_id,
        "published_revision": menu.published_revision_no,
        "published_doc": menu.published_doc,
        "revisions": revisions.iter().map(revision_json).collect::<Vec<_>>(),
        "schema": menu_schema_json(),
        "catalog": catalog(),
        "brand": brand,
        "menu_button_text": menu_button_text,
        "lint": lint,
        "bound_bots": bound_bots,
        "affected_bots": affected_bots,
    })))
}

/// `POST /api/admin/menus/{id}/brand`：改品牌三字段（品牌名 / 官方频道 / 菜单按钮文案）。
#[derive(Deserialize)]
pub(super) struct MenuBrandReq {
    pub brand_name: String,
    #[serde(default)]
    pub official_channel: Option<String>,
    #[serde(default)]
    pub menu_button: Option<String>,
}

pub(super) async fn admin_update_menu_brand(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(req): Json<MenuBrandReq>,
) -> ApiResult {
    let current = st
        .engine
        .storage
        .get_menu(id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("menu {id}")))?;
    let name = req.brand_name.trim().to_string();
    if name.is_empty() {
        return Err(ApiError::bad_request("品牌名不能为空"));
    }
    let existing = st.engine.storage.list_menus().await?;
    if existing
        .iter()
        .any(|m| m.id != id && m.brand_name.trim() == name)
    {
        return Err(ApiError::bad_request("品牌名已存在"));
    }
    // 缺省字段保留现值（只改名时不丢官方频道与按钮文案）。
    let official_channel = req
        .official_channel
        .unwrap_or_else(|| current.official_channel.clone());
    let menu_button = req.menu_button.unwrap_or_else(|| current.menu_button.clone());
    let menu = st
        .engine
        .storage
        .update_menu_brand(id, &name, &official_channel, &menu_button, None)
        .await?;
    audit(
        &st,
        "menu.brand.update",
        &format!("menu:{id}"),
        json!({
            "brand_name": menu.brand_name,
            "official_channel": menu.official_channel,
            "menu_button": menu.menu_button,
        }),
    )
    .await;
    let brand = menu.brand();
    let menu_button_text = brand.menu_button_text();
    Ok(Json(json!({
        "ok": true,
        "menu": menu_row_json(&menu),
        "brand": brand,
        "menu_button_text": menu_button_text,
    })))
}

/// `POST /api/admin/menus/{id}/draft`：保存草稿（允许 lint 不通过的 WIP）。
#[derive(Deserialize)]
pub(super) struct BotMenuDraftReq {
    doc: Value,
}

pub(super) async fn admin_save_menu_draft(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(req): Json<BotMenuDraftReq>,
) -> ApiResult {
    if st.engine.storage.get_menu(id).await?.is_none() {
        return Err(ApiError::not_found(format!("menu {id}")));
    }
    let doc = parse_menu_doc(&req.doc)?;
    validate_templates(&doc)?;
    let lint = lint_json(&doc);
    let normalized = serde_json::to_value(&doc)
        .map_err(|e| ApiError::bad_request(format!("菜单序列化失败：{e}")))?;
    let saved = st.engine.storage.save_menu_draft(id, &normalized, None).await?;
    audit(&st, "menu.draft.save", &format!("menu:{id}"), json!({ "ok": lint.get("ok").and_then(Value::as_bool).unwrap_or(false) })).await;
    Ok(Json(json!({
        "ok": true,
        "menu_id": id,
        "draft_doc": saved.draft_doc,
        "updated_at": saved.updated_at,
        "lint": lint,
    })))
}

/// `POST /api/admin/menus/{id}/publish`：发布（doc 缺省取该菜单草稿）。
#[derive(Deserialize)]
pub(super) struct BotMenuPublishReq {
    #[serde(default)]
    doc: Option<Value>,
    #[serde(default)]
    note: String,
}

pub(super) async fn admin_publish_menu(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(req): Json<BotMenuPublishReq>,
) -> ApiResult {
    let menu = st
        .engine
        .storage
        .get_menu(id)
        .await?
        .ok_or_else(|| ApiError::not_found(format!("menu {id}")))?;
    let doc_value = match req.doc {
        Some(v) => v,
        None => {
            if has_menu_doc(&menu.draft_doc) {
                menu.draft_doc
            } else {
                return Err(ApiError::bad_request("还没有可发布的菜单草稿"));
            }
        }
    };
    let doc = parse_menu_doc(&doc_value)?;
    validate_templates(&doc)?;
    let report = lint_json(&doc);
    let issues = doc.validate(&catalog());
    if !issues.is_empty() {
        let message = format!("还有 {} 个问题需要先修正，暂时不能发布", issues.len());
        return Err(ApiError {
            status: axum::http::StatusCode::BAD_REQUEST,
            body: json!({ "error": message, "lint": report }),
        });
    }
    let normalized = serde_json::to_value(&doc)
        .map_err(|e| ApiError::bad_request(format!("菜单序列化失败：{e}")))?;
    let rev = st.engine.storage.publish_menu(id, &normalized, None, &req.note).await?;
    audit(&st, "menu.publish", &format!("menu:{id}"), json!({ "version_no": rev.version_no, "note": rev.note })).await;
    let (bound_bots, affected_bots) = bound_and_affected_bots(&st, id).await;
    Ok(Json(json!({
        "ok": true,
        "menu_id": id,
        "revision": revision_json(&rev),
        "lint": report,
        "bound_bots": bound_bots,
        "affected_bots": affected_bots,
    })))
}

/// `POST /api/admin/menus/{id}/rollback` 参数。
#[derive(Deserialize)]
pub(super) struct BotMenuRollbackReq {
    version_no: i32,
    #[serde(default)]
    note: String,
}

pub(super) async fn admin_rollback_menu(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(req): Json<BotMenuRollbackReq>,
) -> ApiResult {
    let rev = st.engine.storage.rollback_menu(id, req.version_no, None, &req.note).await?;
    audit(&st, "menu.rollback", &format!("menu:{id}"), json!({ "to_version": req.version_no, "new_version": rev.version_no })).await;
    Ok(Json(json!({
        "ok": true,
        "menu_id": id,
        "revision": revision_json(&rev),
        "draft_doc": rev.doc,
    })))
}

/// `GET /api/admin/menus/{id}/revisions`：历史版本（version_no DESC 由存储保证）。
pub(super) async fn admin_list_menu_revisions(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
) -> ApiResult {
    let revisions = st.engine.storage.list_menu_revisions(id).await?;
    Ok(Json(json!({
        "menu_id": id,
        "revisions": revisions.iter().map(revision_json).collect::<Vec<_>>(),
    })))
}

/// `GET /api/admin/menu-preview`：手机模拟器预览（pinned 到指定菜单）。
pub(super) async fn admin_preview_bot_menu(
    State(st): State<AdminState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let menu_id = q
        .get("menu_id")
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .and_then(|v| v.parse::<i64>().ok());
    // 渲染身份：该菜单的第一个绑定 BOT，否则 env 第一个 BOT，再否则占位名。
    let selected = match menu_id {
        Some(id) => {
            let bound = match st.engine.storage.list_bot_menu_bindings().await {
                Ok(rows) => rows.into_iter().find(|(_, mid)| *mid == id).map(|(u, _)| u),
                Err(_) => None,
            };
            bound
                .or_else(|| st.config.bot_endpoints.first().map(|b| clean_bot_name(&b.username)))
                .unwrap_or_else(|| "sousou_bot".into())
        }
        None => st
            .config
            .bot_endpoints
            .first()
            .map(|b| clean_bot_name(&b.username))
            .unwrap_or_else(|| "sousou_bot".into()),
    };
    let mode = q.get("mode").map(String::as_str).unwrap_or("draft");
    let uid = q.get("uid").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
    let name = q
        .get("name")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "超级管理员".into());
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
            mode, action, args, page_id, region_key, &extra_inputs, menu_id,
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
            uid, &name, mode, Some(page_id), &runtime_inputs, menu_id,
        ).await;
        Ok(Json(json!(outcome)))
    } else {
        let root = sousou_bot::admin_api::preview_bot_menu_root(
            st.engine.clone(), st.payment.clone(), &selected, public_base_url, uid, &name, mode, menu_id,
        ).await;
        Ok(Json(json!({ "kind": "root", "root": root })))
    }
}
