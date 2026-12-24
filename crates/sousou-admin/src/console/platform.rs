//! 平台能力模块：能力目录、编排 schema、Bot 模拟与品牌配置。
//! 从 console.rs 按平台用例纵切，路由仍由 console::console_routes 统一挂载。

use super::ApiResult;
use axum::{
    extract::State,
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use crate::AdminState;

fn capability_catalog_json() -> Vec<Value> {
    use sousou_bot::capabilities::{arg_spec, CapabilityArgSpec, CapabilityStatus, CAPABILITIES};
    CAPABILITIES
        .iter()
        .map(|c| {
            let args = match arg_spec(c.id) {
                Some(CapabilityArgSpec::Select(options)) => json!({
                    "kind": "select",
                    "options": options.iter().map(|o| json!({ "value": o.value, "label": o.label })).collect::<Vec<_>>(),
                }),
                Some(CapabilityArgSpec::Text(placeholder)) => json!({
                    "kind": "text",
                    "placeholder": placeholder,
                }),
                None => Value::Null,
            };
            json!({
                "id": c.id,
                "title": c.title,
                "group": c.group,
                "status": match c.status {
                    CapabilityStatus::Ready => "ready",
                    CapabilityStatus::Planned => "planned",
                },
                "surfaces": c.surfaces.iter().map(|s| match s {
                    sousou_bot::capabilities::Surface::Telegram => "telegram",
                    sousou_bot::capabilities::Surface::MiniApp => "miniapp",
                    sousou_bot::capabilities::Surface::Orchestrator => "orchestrator",
                }).collect::<Vec<_>>(),
                "miniapp": match c.miniapp {
                    sousou_bot::capabilities::MiniappPolicy::Frozen => "frozen",
                    sousou_bot::capabilities::MiniappPolicy::Rebuilt => "rebuilt",
                    sousou_bot::capabilities::MiniappPolicy::Absent => "absent",
                },
                "args": args,
            })
        })
        .collect()
}

pub(super) async fn admin_list_capabilities() -> ApiResult {
    Ok(Json(json!({ "capabilities": capability_catalog_json() })))
}

/// 编排页唯一 schema：能力（含参数规格）、内置页面、榜单、快捷动作、特殊页。
/// 后台 JS 不再硬编码这些清单，所有选项都来自这里。
pub(super) async fn admin_orchestration_schema(State(st): State<AdminState>) -> ApiResult {
    let registry = sousou_bot::menu::registry::schema_json();
    let mut builtin_pages = Vec::new();
    if let Some(mods) = registry.get("modules").and_then(Value::as_array) {
        for m in mods {
            let module_title = m.get("title").and_then(Value::as_str).unwrap_or("");
            if let Some(pages) = m.get("pages").and_then(Value::as_array) {
                for page in pages {
                    builtin_pages.push(json!({
                        "key": page.get("page_key").and_then(Value::as_str).unwrap_or(""),
                        "title": page.get("title").and_then(Value::as_str).unwrap_or(""),
                        "group": module_title,
                        "description": "",
                        "admin_route": Value::Null,
                    }));
                }
            }
        }
    }
    let defs = st.engine.storage.list_ranking_defs().await.unwrap_or_default();
    let boards: Vec<Value> = sousou_bot::pages::ordered_ranking_defs(&defs)
        .into_iter()
        .map(|d| json!({ "key": d.key, "title": d.title }))
        .collect();
    let brand = sousou_bot::brand::load(&st.engine).await;
    Ok(Json(json!({
        "modules": registry.get("modules").cloned().unwrap_or_else(|| json!([])),
        "blocks": registry.get("blocks").cloned().unwrap_or_else(|| json!([])),
        "actions": registry.get("actions").cloned().unwrap_or_else(|| json!([])),
        "system_actions": registry.get("system_actions").cloned().unwrap_or_else(|| json!([])),
        "capabilities": capability_catalog_json(),
        "builtin_pages": builtin_pages,
        "boards": boards,
        "body_vars": {
            "config": sousou_bot::body_vars::CONFIG_VARS,
            "dynamic": sousou_bot::body_vars::DYNAMIC_VARS,
        },
        "body_templates": sousou_bot::body_vars::all_templates(),
        "page_template_keys": sousou_bot::body_vars::page_template_keys(),
        "brand": brand,
        "menu_button_text": brand.menu_button_text(),
        "bot_username": st.config.bot_endpoints.first().map(|b| b.username.clone()),
        "input_field_placeholder": sousou_bot::handlers::INPUT_FIELD_PLACEHOLDER,
        "reply_keyboard": sousou_bot::handlers::REPLY_KEYBOARD
            .iter()
            .map(|(_, label, capability)| json!({ "label": label, "capability": capability }))
            .collect::<Vec<_>>(),
        "commands": sousou_bot::commands::COMMANDS
            .iter()
            .map(|c| json!({
                "name": c.name,
                "description": c.description,
                "scope": match c.scope {
                    sousou_bot::commands::CommandScope::Private => "private",
                    sousou_bot::commands::CommandScope::GroupMember => "group_member",
                    sousou_bot::commands::CommandScope::GroupAdmin => "group_admin",
                },
                "capability": c.capability,
                "published": c.published,
            }))
            .collect::<Vec<_>>(),
    })))
}

#[derive(Deserialize)]
pub(super) struct BotSimulateReq {
    pub text: String,
    #[serde(default)]
    pub uid: Option<i64>,
    #[serde(default)]
    pub name: Option<String>,
    /// 可选：真实搜索回调 `s:...`，用于编排预览里实时切换搜索结果页。
    #[serde(default)]
    pub callback: Option<String>,
}

/// 编排页手机模拟器：调用与线上 Bot 相同的渲染/搜索函数处理一条命令或关键词消息（只读无副作用）。
pub(super) async fn admin_bot_simulate(
    State(st): State<AdminState>,
    Json(req): Json<BotSimulateReq>,
) -> ApiResult {
    let username = st
        .config
        .bot_endpoints
        .first()
        .map(|b| b.username.clone())
        .unwrap_or_else(|| "sousou_bot".to_string());
    let uid = req.uid.unwrap_or(0);
    let name = req
        .name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "超级管理员".to_string());
    let page = match req.callback.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(callback) => {
            sousou_bot::handlers::simulate_bot_search_callback(
                st.engine.clone(),
                st.payment.clone(),
                &username,
                st.config.public_base_url.clone(),
                uid,
                &req.text,
                callback,
            )
            .await
        }
        None => {
            sousou_bot::handlers::simulate_bot_message(
                st.engine.clone(),
                st.payment.clone(),
                &username,
                st.config.public_base_url.clone(),
                uid,
                &name,
                &req.text,
            )
            .await
        }
    };
    Ok(Json(json!({ "page": page })))
}

pub(super) async fn admin_get_brand(State(st): State<AdminState>) -> ApiResult {
    let brand = sousou_bot::brand::load(&st.engine).await;
    Ok(Json(json!({ "brand": brand })))
}

#[derive(Deserialize)]
pub(super) struct BrandSettingsReq {
    pub name: Option<String>,
    pub latin: Option<String>,
    pub official_channel: Option<String>,
    pub backup_bot: Option<String>,
    pub menu_button: Option<String>,
}

/// 系统设置：品牌变量（品牌名 / 英文名 / 官方频道 / 备用号）。
pub(super) async fn admin_set_brand(
    State(st): State<AdminState>,
    Json(req): Json<BrandSettingsReq>,
) -> ApiResult {
    let pairs = [
        (sousou_bot::brand::KEY_BRAND_NAME, req.name),
        (sousou_bot::brand::KEY_BRAND_LATIN, req.latin),
        (sousou_bot::brand::KEY_BRAND_CHANNEL, req.official_channel),
        (sousou_bot::brand::KEY_BRAND_BACKUP, req.backup_bot),
        (sousou_bot::brand::KEY_BRAND_MENU_BUTTON, req.menu_button),
    ];
    for (key, value) in pairs {
        if let Some(v) = value {
            let v = v.trim().to_string();
            // 留空即恢复默认值（存 null，读取时回退 Brand::default）。
            let stored = if v.is_empty() { json!(null) } else { json!(v) };
            st.engine.storage.put_setting(key, &stored).await?;
        }
    }
    let brand = sousou_bot::brand::load(&st.engine).await;
    Ok(Json(json!({ "ok": true, "brand": brand })))
}
