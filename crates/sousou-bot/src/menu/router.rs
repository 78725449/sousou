use sousou_core::*;

use crate::handlers::BotRuntimeContext;

use super::registry::{find_module, registry_view};
use super::resolver::{resolve_effective_menu, EffectiveMenu, MenuMode};
use super::surface_bot::{internal_page_plan, root_plan};

#[derive(Debug, Clone)]
pub enum MenuRouterOutcome {
    Render(RenderPlan),
    Legacy { capability: String, args: Vec<String> },
    Toast(String),
    RefreshRoot { message: Option<String> },
    Search { query: String },
}

pub fn is_menu_action_key(_ctx: &BotRuntimeContext, key: &str) -> bool {
    // Cheap syntactic check: v3 action keys are <=12 base62 chars and never contain dots.
    // Legacy capability callbacks contain dots (e.g. me.overview) and fall through to old dispatcher.
    is_valid_short_key(key) && !key.contains('.')
}


pub async fn is_known_action_key(ctx: &BotRuntimeContext, key: &str) -> bool {
    if !is_menu_action_key(ctx, key) {
        return false;
    }
    let effective = resolve_effective_menu(ctx, MenuMode::Published).await;
    effective.doc.actions.contains_key(key)
}

pub async fn handle_node(
    ctx: &BotRuntimeContext,
    uid: i64,
    _display_name: &str,
    node_key: &str,
    mode: MenuMode,
) -> MenuRouterOutcome {
    let effective = resolve_effective_menu(ctx, mode).await;
    if !super::surface_bot::node_exists_enabled(&effective, node_key) {
        return MenuRouterOutcome::RefreshRoot {
            message: Some("菜单已更新，正在为你刷新…".into()),
        };
    }
    let page_key = internal_page_key(node_key);
    MenuRouterOutcome::Render(internal_page_plan(ctx, uid, &effective, &page_key))
}

pub async fn handle_action_key(
    ctx: &BotRuntimeContext,
    uid: i64,
    _display_name: &str,
    action_key: &str,
    mode: MenuMode,
) -> MenuRouterOutcome {
    let effective = resolve_effective_menu(ctx, mode).await;
    let Some(action) = effective.doc.actions.get(action_key).cloned() else {
        return MenuRouterOutcome::RefreshRoot {
            message: Some("菜单已更新，正在为你刷新…".into()),
        };
    };
    let node = effective
        .doc
        .nodes
        .iter()
        .find(|n| n.enabled && n.action_key.as_deref() == Some(action_key));
    let Some(node) = node else {
        return MenuRouterOutcome::RefreshRoot {
            message: Some("该按钮已下线，正在返回首页…".into()),
        };
    };

    // Runtime scope / schema validation: same lint as editor and publish.
    let report = lint_menu(&effective.doc, &registry_view());
    if report
        .errors
        .iter()
        .any(|e| e.action_key.as_deref() == Some(action_key))
    {
        return MenuRouterOutcome::Toast("该按钮配置有误，请联系管理员修正".into());
    }

    dispatch_action(ctx, uid, &effective, &node, &action).await
}

async fn dispatch_action(
    ctx: &BotRuntimeContext,
    uid: i64,
    effective: &EffectiveMenu,
    node: &PlacementNode,
    action: &ActionRef,
) -> MenuRouterOutcome {
    if ctx.owner_tg_uid.is_some()
        && action.module_key == "clone"
        && !ctx.preview
    {
        return MenuRouterOutcome::Toast("请从主 BOT 创建克隆机器人".into());
    }
    match action.verb {
        ActionVerb::OpenPage => {
            let Some(module) = find_module(&action.module_key) else {
                return MenuRouterOutcome::Toast("这个功能暂不可用".into());
            };
            if module.meta().status == super::registry::ModuleStatus::Planned {
                return MenuRouterOutcome::Toast(format!("{} 暂未开放", module.meta().title));
            }
            let cx = super::registry::ModuleContext {
                ctx: ctx.clone(),
                uid,
                display_name: String::new(),
            };
            match module.render_page(&cx, &action.target, &action.params).await {
                Ok(mut plan) => {
                    if let Err(e) = super::surface_bot::apply_page_body_override(
                        &mut plan, &effective.doc, &action.target, &ctx.brand,
                    ) {
                        tracing::warn!("menu page {} body template invalid: {e}", action.target);
                    }
                    plan.page_key = Some(action.target.clone());
                    plan.node_key = Some(node.node_key.clone());
                    MenuRouterOutcome::Render(plan)
                }
                Err(e) => {
                    tracing::warn!("menu module {} page {} failed: {}", action.module_key, action.target, e);
                    MenuRouterOutcome::Toast("页面加载失败，请稍后重试".into())
                }
            }
        }
        ActionVerb::Run => MenuRouterOutcome::Legacy {
            capability: action.target.clone(),
            args: action.target_args(),
        },
        ActionVerb::Search => {
            let query = action
                .params
                .get("q")
                .and_then(|v| v.as_str())
                .or_else(|| action.params.get("keyword").and_then(|v| v.as_str()))
                .unwrap_or(&action.target)
                .trim()
                .to_string();
            if query.is_empty() {
                MenuRouterOutcome::Toast("还没有设置搜索关键词".into())
            } else {
                MenuRouterOutcome::Search { query }
            }
        }
        ActionVerb::OpenUrl | ActionVerb::OpenWebapp => {
            // These are rendered as native URL/WebApp buttons; a stale callback falls back to home.
            MenuRouterOutcome::Toast("请点击按钮重新打开链接".into())
        }
        ActionVerb::CopyText => {
            let mut plan = RenderPlan::simple("复制内容", format!("<code>{}</code>", escape_html(&action.target)));
            plan.rows.push(vec![RenderButton {
                label: "🏠 返回首页".into(),
                action: RenderButtonAction::Callback { data: "a:nav.start".into() },
                style: "default".into(),
                node_key: None,
                action_key: None,
            }]);
            MenuRouterOutcome::Render(plan)
        }
        ActionVerb::DynamicVar => {
            let value = resolve_dynamic_var(ctx, uid, &action.target);
            let mut plan = RenderPlan::simple("动态变量", value);
            plan.rows.push(vec![RenderButton {
                label: "🏠 返回首页".into(),
                action: RenderButtonAction::Callback { data: "a:nav.start".into() },
                style: "default".into(),
                node_key: None,
                action_key: None,
            }]);
            MenuRouterOutcome::Render(plan)
        }
        ActionVerb::PromptInput => MenuRouterOutcome::Toast("请直接发送文字内容".into()),
        ActionVerb::Text => MenuRouterOutcome::Render(RenderPlan::simple("", action.target.clone())),
        ActionVerb::NavHome => MenuRouterOutcome::Render(root_plan(ctx, uid, effective)),
        ActionVerb::NavBack => {
            let parent_page = node.page_key.clone();
            if parent_page == ROOT_PAGE_KEY {
                MenuRouterOutcome::Render(root_plan(ctx, uid, effective))
            } else if node_key_from_internal_page(&parent_page).is_some() {
                MenuRouterOutcome::Render(internal_page_plan(ctx, uid, effective, &parent_page))
            } else {
                MenuRouterOutcome::Render(root_plan(ctx, uid, effective))
            }
        }
    }
}

fn escape_html(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn resolve_dynamic_var(ctx: &BotRuntimeContext, uid: i64, name: &str) -> String {
    match name {
        "推荐位" => "发现推荐位（实时）".to_string(),
        "分类提示" => "选择分类后查看对应关键词".to_string(),
        "时间窗" => "近三天".to_string(),
        "热搜词列表" => "当前热搜词（实时）".to_string(),
        "示例值" => "示例值（来自示例模块）".to_string(),
        _ => {
            let _ = (ctx, uid);
            name.to_string()
        }
    }
}

pub async fn root_outcome(ctx: &BotRuntimeContext, uid: i64, mode: MenuMode) -> MenuRouterOutcome {
    let effective = resolve_effective_menu(ctx, mode).await;
    MenuRouterOutcome::Render(root_plan(ctx, uid, &effective))
}
