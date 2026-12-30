//! 菜单（品牌）编排 API —— §13.3 新语义（命令是主体）。
//!
//! 一个菜单 = 一个品牌：`menus` 表是唯一事实源（品牌名 / 官方频道 / 菜单按钮），
//! 草稿与发布 = 三张编排表（`copy_override` / `nav_button` / `entry`）的当前值与
//! `revision.payload` 快照。
//!
//! **命令清单、流程骨架、默认文案在代码里**（`sousou_bot::admin_api::command_catalog`），
//! 编排只能改「哪句话被改了 / 加了哪些按钮 / 给了哪些入口 / 启动编排」。
//! 旧的 MenuDoc 页面树编辑器（draft/publish 整包 doc、lint）已按 §11 步骤 8 删除。

use super::{audit, ApiError, ApiResult};
use axum::{
    extract::{Path, Query, State},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use crate::AdminState;
use sousou_core::flow::store::{CopyOverride, FlowEntry, NavButton};
use sousou_core::flow::{OverrideField, OverrideTarget};
use sousou_core::models::BotInstance;

/// 菜单行的列表投影（`GET /api/admin/menus` 与各处 `menu` 字段统一用这一形状）。
///
/// `published_revision` = 该菜单已发布快照的条数（新模型快照在 `revision` 表，
/// 不再有 `menus.published_revision_no`；0 = 还没发布过）。
fn menu_row_json(menu: &sousou_core::menu::Menu, published_revision: i64) -> Value {
    json!({
        "id": menu.id,
        "brand_name": menu.brand_name,
        "official_channel": menu.official_channel,
        "menu_button": menu.menu_button,
        "published_revision": (published_revision > 0).then_some(published_revision),
        "updated_at": menu.updated_at,
    })
}

fn clean_bot_name(raw: &str) -> String {
    sousou_core::peer_identity::normalize_public_username(raw)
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

// ---------------------------------------------------------------------------
// 读：命令目录 / 菜单快照 / 历史版本
// ---------------------------------------------------------------------------

/// 该菜单已发布快照条数（= 前台「已发布 vN」的 N；0 = 未发布）。
async fn published_revision_count(st: &AdminState, menu_id: i64) -> i64 {
    st.engine
        .storage
        .list_flow_revisions(menu_id)
        .await
        .map(|rows| rows.len() as i64)
        .unwrap_or(0)
}

/// `GET /api/admin/commands`：代码注册表的只读投影（§13.3 左列）。
pub(super) async fn admin_list_commands() -> ApiResult {
    Ok(Json(json!(sousou_bot::admin_api::command_catalog())))
}

/// `GET /api/admin/menus`：全部菜单（id ASC 由存储保证）+ 主品牌。
pub(super) async fn admin_list_menus(State(st): State<AdminState>) -> ApiResult {
    let menus = st.engine.storage.list_menus().await?;
    let brand = sousou_core::brand::primary_brand(st.engine.storage.as_ref()).await;
    let mut rows = Vec::with_capacity(menus.len());
    for m in &menus {
        let published = published_revision_count(&st, m.id).await;
        rows.push(menu_row_json(m, published));
    }
    Ok(Json(json!({
        "menus": rows,
        "brand": brand,
    })))
}

/// `GET /api/admin/menus/{id}`：编辑页快照（§13.3）。
///
/// `overrides` / `nav_buttons` / `entries` 来自三张编排表；`start_flow` 从
/// `entry(kind = start_flow)` 的 `ref` 解出 step 列表（无则 `[]`）。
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
    let store = st.engine.storage.as_ref();
    let overrides = store.list_copy_overrides(id).await.unwrap_or_default();
    let nav_buttons = store.list_nav_buttons(id).await.unwrap_or_default();
    let entries = store.list_entries(id).await.unwrap_or_default();
    let revisions = store.list_flow_revisions(id).await.unwrap_or_default();
    let (bound_bots, affected_bots) = bound_and_affected_bots(&st, id).await;
    let start_flow = start_flow_of(&entries);
    let published = revisions.len() as i64;
    Ok(Json(json!({
        "menu": menu_row_json(&menu, published),
        "brand": menu.brand(),
        "overrides": overrides,
        "nav_buttons": nav_buttons,
        "entries": entries,
        "start_flow": start_flow,
        "revisions": revisions.iter().map(revision_json).collect::<Vec<_>>(),
        "published_revision": (published > 0).then_some(published),
        "bound_bots": bound_bots,
        "affected_bots": affected_bots,
    })))
}

/// 从 `entry` 行里取 `start_flow` 的 step 列表（`ref` 是 JSON 数组）。
fn start_flow_of(entries: &[FlowEntry]) -> Vec<Value> {
    entries
        .iter()
        .find(|e| e.kind == "start_flow")
        .and_then(|e| serde_json::from_str::<Vec<Value>>(&e.ref_id).ok())
        .unwrap_or_default()
}

fn revision_json(rev: &sousou_core::flow::store::FlowRevision) -> Value {
    json!({
        "id": rev.id,
        "menu_id": rev.menu_id,
        "payload": rev.payload,
        "published_at": rev.published_at,
        "published_by": rev.published_by,
    })
}

/// `GET /api/admin/menus/{id}/revisions`：发布快照（id DESC 由存储保证）。
pub(super) async fn admin_list_menu_revisions(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
) -> ApiResult {
    let revisions = st.engine.storage.list_flow_revisions(id).await?;
    Ok(Json(json!({
        "menu_id": id,
        "revisions": revisions.iter().map(revision_json).collect::<Vec<_>>(),
    })))
}

// ---------------------------------------------------------------------------
// 写：覆盖 / 导航按钮 / 入口
// ---------------------------------------------------------------------------

/// `POST /api/admin/menus`：新建菜单（= 新品牌）。
#[derive(Deserialize)]
pub(super) struct MenuCreateReq {
    pub brand_name: String,
    #[serde(default)]
    pub official_channel: Option<String>,
    #[serde(default)]
    pub menu_button: Option<String>,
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
    Ok(Json(json!({ "ok": true, "menu": menu_row_json(&menu, 0) })))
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
        "menu": menu_row_json(&menu, published_revision_count(&st, id).await),
        "brand": brand,
        "menu_button_text": menu_button_text,
    })))
}

/// `PUT /api/admin/menus/{id}/overrides`：upsert 一条覆盖；`value` 为空 = 撤销（删行）。
#[derive(Deserialize)]
pub(super) struct OverrideReq {
    pub target_kind: String,
    pub target_id: String,
    pub field: String,
    #[serde(default)]
    pub value: String,
}

pub(super) async fn admin_put_override(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(req): Json<OverrideReq>,
) -> ApiResult {
    ensure_menu_exists(&st, id).await?;
    let kind = OverrideTarget::parse(req.target_kind.trim())
        .ok_or_else(|| ApiError::bad_request("target_kind 只能是 command / step / button"))?;
    let field = OverrideField::parse(req.field.trim())
        .ok_or_else(|| {
            ApiError::bad_request(
                "field 只能是 description / entry_hint / title / prompt / placeholder / hint / label",
            )
        })?;
    let target_id = req.target_id.trim().to_string();
    if target_id.is_empty() {
        return Err(ApiError::bad_request("target_id 不能为空"));
    }
    // §6 约束 15：覆盖键必须命中代码里声明的 step / button；对不上 → 拒绝。
    let key_error = validate_override_key(&st, kind, &target_id, field);
    if let Some(message) = key_error {
        return Err(ApiError::bad_request(message));
    }
    let store = st.engine.storage.as_ref();
    let value = req.value.trim().to_string();
    if value.is_empty() {
        store
            .delete_copy_override(id, kind.as_str(), &target_id, field.as_str())
            .await?;
    } else {
        store
            .upsert_copy_override(&CopyOverride {
                menu_id: id,
                target_kind: kind.as_str().into(),
                target_id,
                field: field.as_str().into(),
                value,
            })
            .await?;
    }
    audit(
        &st,
        "menu.override.put",
        &format!("menu:{id}"),
        json!({ "target_kind": kind.as_str(), "field": field.as_str() }),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

/// 覆盖键校验（§6 约束 15）：`button/<id>.label` 必须是注册表里某条 flow 的
/// 按钮（或选择项）id；`step/<id>.*` 必须是某条 flow 的 step id；
/// `command/<name>.{description,entry_hint}` 必须是注册表里的命令名。
fn validate_override_key(
    _st: &AdminState,
    kind: OverrideTarget,
    target_id: &str,
    field: OverrideField,
) -> Option<String> {
    let catalog = sousou_bot::admin_api::command_catalog();
    match kind {
        OverrideTarget::Command => {
            // command 只能覆盖 description / entry_hint；名字必须在注册表里。
            if !matches!(field, OverrideField::Description | OverrideField::EntryHint) {
                return Some(format!("命令级覆盖只支持 description / entry_hint，不接受 {}", field.as_str()));
            }
            if !catalog.commands.iter().any(|c| c.name == target_id) {
                return Some(format!("命令 `{target_id}` 不在注册表里"));
            }
            None
        }
        OverrideTarget::Step => {
            if matches!(field, OverrideField::Description | OverrideField::EntryHint | OverrideField::Label)
                && matches!(field, OverrideField::Label)
            {
                return Some("按钮 label 请用 target_kind=button".into());
            }
            let found = catalog
                .commands
                .iter()
                .flat_map(|c| c.steps.iter())
                .any(|s| s.id == target_id);
            if found {
                None
            } else {
                Some(format!("step `{target_id}` 不在任何 flow 里"))
            }
        }
        OverrideTarget::Button => {
            if !matches!(field, OverrideField::Label) {
                return Some("按钮级覆盖只支持 label".into());
            }
            let found = catalog
                .commands
                .iter()
                .flat_map(|c| c.steps.iter())
                .flat_map(|s| s.buttons.iter().map(move |b| (s, b)))
                .any(|(_, b)| b.id == target_id)
                || catalog
                    .commands
                    .iter()
                    .flat_map(|c| c.steps.iter())
                    .flat_map(|s| s.options.iter())
                    .any(|o| o.id == target_id);
            if found {
                None
            } else {
                Some(format!("button `{target_id}` 不在任何 flow 的 step / 选项里"))
            }
        }
    }
}

/// `POST /api/admin/menus/{id}/nav-buttons`：新增编排按钮（`owner_kind` +
/// `binding_kind` + `binding_ref` + `label`）。
#[derive(Deserialize)]
pub(super) struct NavButtonReq {
    pub owner_kind: String,
    #[serde(default)]
    pub owner_id: Option<String>,
    pub binding_kind: String,
    pub binding_ref: String,
    pub label: String,
    #[serde(default)]
    pub sort: Option<i32>,
}

pub(super) async fn admin_add_nav_button(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(req): Json<NavButtonReq>,
) -> ApiResult {
    ensure_menu_exists(&st, id).await?;
    let row = nav_button_from_req(id, 0, req)?;
    let new_id = st.engine.storage.upsert_nav_button(&row).await?;
    audit(
        &st,
        "menu.nav_button.add",
        &format!("menu:{id}"),
        json!({ "id": new_id, "owner_kind": row.owner_kind, "label": row.label }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "id": new_id })))
}

fn nav_button_from_req(menu_id: i64, id: i64, req: NavButtonReq) -> Result<NavButton, ApiError> {
    let owner_kind = req.owner_kind.trim();
    if !matches!(owner_kind, "home" | "start_welcome" | "command_step") {
        return Err(ApiError::bad_request(
            "owner_kind 只能是 home / start_welcome / command_step",
        ));
    }
    let binding_kind = req.binding_kind.trim();
    if !matches!(binding_kind, "command" | "url") {
        return Err(ApiError::bad_request("binding_kind 只能是 command / url"));
    }
    let binding_ref = req.binding_ref.trim().to_string();
    if binding_ref.is_empty() {
        return Err(ApiError::bad_request("binding_ref 不能为空"));
    }
    let label = req.label.trim().to_string();
    if label.is_empty() {
        return Err(ApiError::bad_request("label 不能为空"));
    }
    Ok(NavButton {
        id,
        menu_id,
        owner_kind: owner_kind.into(),
        owner_id: req.owner_id.unwrap_or_default(),
        binding_kind: binding_kind.into(),
        binding_ref,
        label,
        sort: req.sort.unwrap_or(0),
    })
}

/// `PATCH /api/admin/menus/{id}/nav-buttons/{button_id}`：改 label / 指向 / 排序。
#[derive(Deserialize)]
pub(super) struct NavButtonPatch {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub binding_kind: Option<String>,
    #[serde(default)]
    pub binding_ref: Option<String>,
    #[serde(default)]
    pub sort: Option<i32>,
}

pub(super) async fn admin_patch_nav_button(
    State(st): State<AdminState>,
    Path((id, button_id)): Path<(i64, i64)>,
    Json(req): Json<NavButtonPatch>,
) -> ApiResult {
    let rows = st.engine.storage.list_nav_buttons(id).await?;
    let mut row = rows
        .into_iter()
        .find(|b| b.id == button_id)
        .ok_or_else(|| ApiError::not_found(format!("nav_button {button_id}")))?;
    if let Some(label) = req.label {
        let label = label.trim().to_string();
        if label.is_empty() {
            return Err(ApiError::bad_request("label 不能为空"));
        }
        row.label = label;
    }
    if let Some(kind) = req.binding_kind {
        let kind = kind.trim();
        if !matches!(kind, "command" | "url") {
            return Err(ApiError::bad_request("binding_kind 只能是 command / url"));
        }
        row.binding_kind = kind.into();
    }
    if let Some(reference) = req.binding_ref {
        let reference = reference.trim().to_string();
        if reference.is_empty() {
            return Err(ApiError::bad_request("binding_ref 不能为空"));
        }
        row.binding_ref = reference;
    }
    if let Some(sort) = req.sort {
        row.sort = sort;
    }
    st.engine.storage.upsert_nav_button(&row).await?;
    audit(
        &st,
        "menu.nav_button.patch",
        &format!("menu:{id}"),
        json!({ "id": button_id }),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

/// `DELETE /api/admin/menus/{id}/nav-buttons/{button_id}`。
pub(super) async fn admin_delete_nav_button(
    State(st): State<AdminState>,
    Path((id, button_id)): Path<(i64, i64)>,
) -> ApiResult {
    st.engine.storage.delete_nav_button(id, button_id).await?;
    audit(
        &st,
        "menu.nav_button.delete",
        &format!("menu:{id}"),
        json!({ "id": button_id }),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

/// `PUT /api/admin/menus/{id}/entries/{kind}`：授予一个入口。
///
/// `kind = start_flow` 时 `ref` 是 step 列表 JSON（`[{"kind":"welcome"}, ...]`）。
#[derive(Deserialize)]
pub(super) struct EntryReq {
    #[serde(default)]
    pub r#ref: String,
    #[serde(default)]
    pub published: Option<bool>,
    #[serde(default)]
    pub sort: Option<i32>,
}

pub(super) async fn admin_put_entry(
    State(st): State<AdminState>,
    Path((id, kind)): Path<(i64, String)>,
    Json(req): Json<EntryReq>,
) -> ApiResult {
    ensure_menu_exists(&st, id).await?;
    if sousou_core::flow::EntryKind::parse(kind.trim()).is_none() {
        return Err(ApiError::bad_request(
            "kind 只能是 command_menu / chat_menu_button / deep_link / start_flow",
        ));
    }
    let kind = kind.trim().to_string();
    let reference = req.r#ref.trim().to_string();
    if kind == "start_flow" {
        // §6 约束 11：welcome 最多一次且在最前；command 必须存在且 scope=bot、
        // admin_only=false；home 最多一次。非法 → 拒绝（不是静默丢弃）。
        let steps: Vec<sousou_core::flow::StartStep> = serde_json::from_str(&reference)
            .map_err(|e| ApiError::bad_request(format!("start_flow 不是合法的 step 列表：{e}")))?;
        if let Err(errors) = sousou_core::flow::validate_start_steps(&steps) {
            return Err(ApiError::bad_request(errors.join("；")));
        }
        let catalog = sousou_bot::admin_api::command_catalog();
        let commands: Vec<sousou_core::flow::CommandSpec> = catalog
            .commands
            .into_iter()
            .map(|c| sousou_core::flow::CommandSpec {
                name: c.name,
                aliases: c.aliases,
                scope: match c.scope {
                    "group" => sousou_core::flow::EntryScope::Group,
                    "channel" => sousou_core::flow::EntryScope::Channel,
                    _ => sousou_core::flow::EntryScope::Bot,
                },
                admin_only: c.admin_only,
                description: c.description,
                flow: c.flow_id,
            })
            .collect();
        if let Err(errors) = sousou_core::flow::validate_start_commands(&steps, &commands) {
            return Err(ApiError::bad_request(errors.join("；")));
        }
        let normalized = serde_json::to_string(&steps)
            .map_err(|e| ApiError::bad_request(format!("start_flow 序列化失败：{e}")))?;
        let row = FlowEntry {
            menu_id: id,
            kind: kind.clone(),
            ref_id: normalized,
            published: req.published.unwrap_or(true),
            sort: req.sort.unwrap_or(0),
        };
        st.engine.storage.upsert_entry(&row).await?;
    } else {
        if reference.is_empty() {
            return Err(ApiError::bad_request("ref 不能为空"));
        }
        let row = FlowEntry {
            menu_id: id,
            kind: kind.clone(),
            ref_id: reference,
            published: req.published.unwrap_or(true),
            sort: req.sort.unwrap_or(0),
        };
        st.engine.storage.upsert_entry(&row).await?;
    }
    audit(
        &st,
        "menu.entry.put",
        &format!("menu:{id}"),
        json!({ "kind": kind }),
    )
    .await;
    Ok(Json(json!({ "ok": true })))
}

/// `DELETE /api/admin/menus/{id}/entries/{kind}`：删一个入口（连同它的 ref）。
#[derive(Deserialize)]
pub(super) struct EntryQuery {
    #[serde(default)]
    pub r#ref: Option<String>,
}

pub(super) async fn admin_delete_entry(
    State(st): State<AdminState>,
    Path((id, kind)): Path<(i64, String)>,
    Query(q): Query<EntryQuery>,
) -> ApiResult {
    let store = st.engine.storage.as_ref();
    let existing = store.list_entries(id).await.unwrap_or_default();
    // 请求里给了 ref 就删那一行；没给 ref 就删该 kind 的全部（entries 是
    // `(menu_id, kind, ref)` 主键，`start_flow` 只有一行）。
    let targets: Vec<String> = existing
        .iter()
        .filter(|e| e.kind == kind)
        .filter(|e| q.r#ref.as_deref().is_none_or(|r| r == e.ref_id))
        .map(|e| e.ref_id.clone())
        .collect();
    for reference in &targets {
        store.delete_entry(id, &kind, reference).await?;
    }
    audit(
        &st,
        "menu.entry.delete",
        &format!("menu:{id}"),
        json!({ "kind": kind, "deleted": targets.len() }),
    )
    .await;
    Ok(Json(json!({ "ok": true, "deleted": targets.len() })))
}

// ---------------------------------------------------------------------------
// 发布 / 回滚 / 预览
// ---------------------------------------------------------------------------

/// `POST /api/admin/menus/{id}/publish`：把三张编排表当前值拍成快照。
#[derive(Deserialize)]
pub(super) struct PublishReq {
    #[serde(default)]
    pub note: String,
}

pub(super) async fn admin_publish_menu(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(req): Json<PublishReq>,
) -> ApiResult {
    ensure_menu_exists(&st, id).await?;
    let store = st.engine.storage.as_ref();
    let overrides = store.list_copy_overrides(id).await.unwrap_or_default();
    let nav_buttons = store.list_nav_buttons(id).await.unwrap_or_default();
    let entries = store.list_entries(id).await.unwrap_or_default();
    // §6 约束 15：发布前校验覆盖键命中代码里声明的 step / button。
    let invalid: Vec<String> = overrides
        .iter()
        .filter_map(|o| {
            let kind = OverrideTarget::parse(&o.target_kind)?;
            let field = OverrideField::parse(&o.field)?;
            validate_override_key(&st, kind, &o.target_id, field)
        })
        .collect();
    if !invalid.is_empty() {
        return Err(ApiError::bad_request(format!(
            "有 {} 条覆盖对不上代码里的 step / button，暂时不能发布：{}",
            invalid.len(),
            invalid.join("；")
        )));
    }
    // §5.1 规则 5：start_flow 的 command 必须存在且 scope=bot、admin_only=false。
    for entry in &entries {
        if entry.kind == "start_flow" {
            let steps: Vec<sousou_core::flow::StartStep> =
                serde_json::from_str(&entry.ref_id).map_err(|e| {
                    ApiError::bad_request(format!("start_flow 不是合法的 step 列表：{e}"))
                })?;
            if let Err(errors) = sousou_core::flow::validate_start_steps(&steps) {
                return Err(ApiError::bad_request(errors.join("；")));
            }
        }
    }
    let payload = json!({
        "copy_overrides": overrides,
        "nav_buttons": nav_buttons,
        "entries": entries,
        "note": req.note,
    });
    let rev = store.insert_flow_revision(id, &payload, None).await?;
    // 「已发布 vN」= 该菜单的快照条数（新模型快照在 `revision` 表）。
    let version_no = store
        .list_flow_revisions(id)
        .await
        .unwrap_or_default()
        .len() as i32;
    audit(
        &st,
        "menu.publish",
        &format!("menu:{id}"),
        json!({ "revision_id": rev.id, "version_no": version_no, "note": req.note }),
    )
    .await;
    let (bound_bots, affected_bots) = bound_and_affected_bots(&st, id).await;
    Ok(Json(json!({
        "ok": true,
        "menu_id": id,
        "revision": revision_json(&rev),
        "version_no": version_no,
        "bound_bots": bound_bots,
        "affected_bots": affected_bots,
    })))
}

/// `POST /api/admin/menus/{id}/rollback` 参数。
#[derive(Deserialize)]
pub(super) struct RollbackReq {
    revision_id: i64,
    #[serde(default)]
    pub note: String,
}

pub(super) async fn admin_rollback_menu(
    State(st): State<AdminState>,
    Path(id): Path<i64>,
    Json(req): Json<RollbackReq>,
) -> ApiResult {
    let store = st.engine.storage.as_ref();
    let rev = store
        .get_flow_revision(req.revision_id)
        .await?
        .filter(|r| r.menu_id == id)
        .ok_or_else(|| ApiError::not_found(format!("revision {}", req.revision_id)))?;
    // 回滚 = 把快照里的三张表写回当前值（追加一条新 revision，旧的不动）。
    let payload = &rev.payload;
    for o in payload.get("copy_overrides").and_then(Value::as_array).into_iter().flatten() {
        if let Ok(row) = serde_json::from_value::<CopyOverride>(o.clone()) {
            let mut row = row;
            row.menu_id = id;
            store.upsert_copy_override(&row).await?;
        }
    }
    for b in payload.get("nav_buttons").and_then(Value::as_array).into_iter().flatten() {
        if let Ok(row) = serde_json::from_value::<NavButton>(b.clone()) {
            let mut row = row;
            row.menu_id = id;
            store.upsert_nav_button(&row).await?;
        }
    }
    for e in payload.get("entries").and_then(Value::as_array).into_iter().flatten() {
        if let Ok(row) = serde_json::from_value::<FlowEntry>(e.clone()) {
            let mut row = row;
            row.menu_id = id;
            store.upsert_entry(&row).await?;
        }
    }
    let mut new_payload = rev.payload.clone();
    if !req.note.trim().is_empty()
        && let Some(obj) = new_payload.as_object_mut()
    {
        obj.insert("note".into(), json!(req.note));
    }
    let new_rev = store
        .insert_flow_revision(id, &new_payload, None)
        .await?;
    audit(
        &st,
        "menu.rollback",
        &format!("menu:{id}"),
        json!({ "to_revision": req.revision_id, "new_revision": new_rev.id }),
    )
    .await;
    Ok(Json(json!({
        "ok": true,
        "menu_id": id,
        "revision": revision_json(&new_rev),
    })))
}

async fn ensure_menu_exists(st: &AdminState, id: i64) -> Result<(), ApiError> {
    if st.engine.storage.get_menu(id).await?.is_none() {
        return Err(ApiError::not_found(format!("menu {id}")));
    }
    Ok(())
}

/// `GET /api/admin/menu-preview`：手机模拟器预览（§13.3 新语义）。
///
/// `menu_id` + `command` + `step?` → 渲染该命令该步骤的屏幕；
/// 不传 `command` 时渲染 `start_flow` 首步（`preview_bot_menu_root`）。
pub(super) async fn admin_preview_bot_menu(
    State(st): State<AdminState>,
    Query(q): Query<HashMap<String, String>>,
) -> ApiResult {
    let menu_id = q
        .get("menu_id")
        .map(|v| v.trim())
        .filter(|v| !v.is_empty())
        .and_then(|v| v.parse::<i64>().ok());
    // 渲染身份：与手机模拟器（`console::platform::simulate_username`）共用同一实现。
    let selected = super::platform::simulate_username(&st, menu_id).await;
    let mode = q.get("mode").map(String::as_str).unwrap_or("draft");
    let uid = q.get("uid").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(0);
    let name = q
        .get("name")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "超级管理员".into());
    let request = super::platform::preview_request(&st, selected, uid, name, mode, menu_id);
    let command = q.get("command").map(String::as_str).filter(|s| !s.is_empty());
    if let Some(command) = command {
        // `scope` = 对象选择器（`bot` 默认 / `group` / `channel`）：同一名字的
        // 命令在群组 / 频道可以各有一条（如 `/config`），预览要按它查。
        let scope = match q.get("scope").map(String::as_str).unwrap_or("bot") {
            "group" => sousou_core::flow::EntryScope::Group,
            "channel" => sousou_core::flow::EntryScope::Channel,
            _ => sousou_core::flow::EntryScope::Bot,
        };
        let step = q.get("step").map(String::as_str).filter(|s| !s.is_empty());
        let outcome = sousou_bot::admin_api::preview_bot_command_step(request, scope, command, step).await;
        return Ok(Json(json!(outcome)));
    }
    let root = sousou_bot::admin_api::preview_bot_menu_root(request).await;
    Ok(Json(json!({ "kind": "root", "root": root })))
}
