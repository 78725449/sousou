use std::collections::BTreeMap;

use sousou_core::*;

use crate::handlers::BotRuntimeContext;
use crate::page_view::{ButtonSpec, PageView};

use super::resolver::EffectiveMenu;

#[derive(Debug, Default, Clone, Copy)]
pub struct BotSurfaceAdapter;

pub trait SurfaceAdapter {
    fn render(&self, plan: &RenderPlan) -> PageView;
    fn parse_callback(&self, raw: &str) -> Option<ActionInvocation>;
}

impl SurfaceAdapter for BotSurfaceAdapter {
    fn render(&self, plan: &RenderPlan) -> PageView {
        let mut rows = Vec::with_capacity(plan.rows.len());
        for row in &plan.rows {
            let mut out = Vec::with_capacity(row.len());
            for b in row {
                let btn = match &b.action {
                    RenderButtonAction::Callback { data } => ButtonSpec::callback(b.label.clone(), data.clone()),
                    RenderButtonAction::Url { url } => ButtonSpec::url(b.label.clone(), url.clone()),
                    RenderButtonAction::Webapp { url } => ButtonSpec::webapp(b.label.clone(), url.clone()),
                    RenderButtonAction::SwitchInline { query } => ButtonSpec::switch_inline(b.label.clone(), query.clone()),
                };
                let mut btn = btn;
                if let Some(nk) = &b.node_key {
                    btn = btn.with_node_key(nk.clone());
                }
                out.push(btn);
            }
            if !out.is_empty() {
                rows.push(out);
            }
        }
        let mut pv = PageView::new(plan.title.clone(), plan.full_text()).with_rows(rows);
        pv.body_template = plan.body_template.as_ref().map(|m| crate::page_view::BodyTemplateMeta {
            key: m.key.clone(),
            default_template: m.default_template.clone(),
            template: m.template.clone(),
            vars: m.vars.clone(),
        });
        pv
    }

    fn parse_callback(&self, raw: &str) -> Option<ActionInvocation> {
        if let Some(key) = raw.strip_prefix("m:") {
            return Some(ActionInvocation {
                action_key: String::new(),
                node_key: Some(key.to_string()),
                page_key: None,
            });
        }
        if let Some(key) = raw.strip_prefix("a:") {
            return Some(ActionInvocation {
                action_key: key.to_string(),
                node_key: None,
                page_key: None,
            });
        }
        None
    }
}

fn rule_context(ctx: &BotRuntimeContext, uid: i64, preview: bool) -> RuleContext {
    RuleContext {
        user_role: if preview {
            match uid { 999 => "admin", 10001 => "owner", _ => "user" }.into()
        } else {
            "user".into()
        },
        user_is_banned: false,
        chat_type: "private".into(),
        bot_id: ctx.bot_id,
        bot_username: ctx.endpoint.username.clone(),
        surface: "bot".into(),
        time_window: "all".into(),
        rollout_bucket: uid.rem_euclid(100),
    }
}

fn node_visible(node: &PlacementNode, rule_ctx: &RuleContext) -> bool {
    node.enabled && node.rule.as_ref().map(|r| r.eval(rule_ctx)).unwrap_or(true)
}

fn action_for_node<'a>(menu: &'a MenuDoc, node: &PlacementNode) -> Option<&'a ActionRef> {
    node.action_key.as_deref().and_then(|k| menu.actions.get(k))
}

fn button_for_node(menu: &MenuDoc, node: &PlacementNode) -> Option<RenderButton> {
    let label = node.display_label();
    if menu.has_children(&node.node_key) {
        return Some(RenderButton {
            label,
            action: RenderButtonAction::Callback {
                data: format!("m:{}", node.node_key),
            },
            style: node.button_style().to_string(),
            node_key: Some(node.node_key.clone()),
            action_key: None,
        });
    }
    let action = action_for_node(menu, node)?;
    let render_action = match action.verb {
        ActionVerb::OpenUrl => RenderButtonAction::Url { url: action.target.clone() },
        ActionVerb::OpenWebapp => RenderButtonAction::Webapp { url: action.target.clone() },
        _ => RenderButtonAction::Callback {
            data: format!("a:{}", action.key),
        },
    };
    Some(RenderButton {
        label,
        action: render_action,
        style: node.button_style().to_string(),
        node_key: Some(node.node_key.clone()),
        action_key: Some(action.key.clone()),
    })
}

fn rows_for_page(menu: &MenuDoc, page_key: &str, rule_ctx: &RuleContext) -> Vec<Vec<RenderButton>> {
    let mut rows: Vec<Vec<RenderButton>> = Vec::new();
    let mut current_slot: Option<i32> = None;
    for node in menu.children_of(page_key) {
        if !node_visible(node, rule_ctx) {
            continue;
        }
        let Some(button) = button_for_node(menu, node) else {
            continue;
        };
        if current_slot != Some(node.slot) {
            rows.push(Vec::new());
            current_slot = Some(node.slot);
        }
        if let Some(row) = rows.last_mut() {
            row.push(button);
        }
    }
    rows
}

pub fn root_plan(ctx: &BotRuntimeContext, uid: i64, menu: &EffectiveMenu) -> RenderPlan {
    let default_tpl = crate::body_vars::default_template("root")
        .unwrap_or_default()
        .to_string();
    let tpl = if menu.doc.root_text.trim().is_empty() {
        default_tpl.clone()
    } else {
        menu.doc.root_text.clone()
    };
    let vars: BTreeMap<String, String> = BTreeMap::new();
    let body = crate::body_vars::resolve_template_owned(&tpl, &ctx.brand, &vars);
    let rule_ctx = rule_context(ctx, uid, ctx.preview);
    let rows = rows_for_page(&menu.doc, ROOT_PAGE_KEY, &rule_ctx);
    RenderPlan {
        title: String::new(),
        body,
        blocks: Vec::new(),
        rows,
        capability: Some("nav.start".into()),
        page_key: Some(ROOT_PAGE_KEY.into()),
        node_key: None,
        new_message: false,
        body_template: Some(RenderBodyTemplate {
            key: "root".into(),
            default_template: default_tpl,
            template: tpl,
            vars,
        }),
    }
}

pub fn render_root(ctx: &BotRuntimeContext, uid: i64, menu: &EffectiveMenu) -> PageView {
    let plan = root_plan(ctx, uid, menu);
    BotSurfaceAdapter.render(&plan)
}

pub fn internal_page_plan(
    ctx: &BotRuntimeContext,
    uid: i64,
    menu: &EffectiveMenu,
    page_key: &str,
) -> RenderPlan {
    let page = menu.doc.page(page_key);
    let owner = node_key_from_internal_page(page_key).and_then(|k| menu.doc.find_node(k));
    let default_tpl = crate::body_vars::default_template("submenu")
        .unwrap_or_default()
        .to_string();
    let mut vars: BTreeMap<String, String> = BTreeMap::new();
    if let Some(owner) = owner {
        vars.insert("按钮名".into(), crate::handlers::html_escape(&owner.display_label()));
    }
    let tpl = page
        .map(|p| p.body_template.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or(&default_tpl)
        .to_string();
    let body = crate::body_vars::resolve_template_owned(&tpl, &ctx.brand, &vars);
    let mut blocks = Vec::new();
    if let Some(page) = page {
        for b in page.blocks.iter().filter(|b| b.enabled) {
            let data = b.data.clone();
            let html = match &data {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Object(m) => m
                    .get("text")
                    .and_then(|v| v.as_str())
                    .or_else(|| m.get("message").and_then(|v| v.as_str()))
                    .unwrap_or("")
                    .to_string(),
                _ => String::new(),
            };
            blocks.push(RenderBlock {
                block_key: b.block_key.clone(),
                title: b
                    .style
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
                html,
                data,
            });
        }
    }
    let rule_ctx = rule_context(ctx, uid, ctx.preview);
    let rows = rows_for_page(&menu.doc, page_key, &rule_ctx);
    RenderPlan {
        title: page.map(|p| p.title.clone()).unwrap_or_default(),
        body,
        blocks,
        rows,
        capability: None,
        page_key: Some(page_key.to_string()),
        node_key: owner.map(|n| n.node_key.clone()),
        new_message: false,
        body_template: Some(RenderBodyTemplate {
            key: "submenu".into(),
            default_template: default_tpl,
            template: tpl,
            vars,
        }),
    }
}

pub fn render_internal_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    menu: &EffectiveMenu,
    page_key: &str,
) -> PageView {
    let plan = internal_page_plan(ctx, uid, menu, page_key);
    BotSurfaceAdapter.render(&plan)
}

/// 应用 `MenuDoc` 页面级正文覆盖：只替换模板并复用同一批动态变量重新解析，
/// 不覆盖业务渲染出的动态数据与按钮。
pub fn apply_page_body_override(
    plan: &mut RenderPlan,
    doc: &MenuDoc,
    page_key: &str,
    brand: &crate::brand::Brand,
) -> std::result::Result<(), String> {
    let Some(page) = doc.page(page_key) else {
        return Ok(());
    };
    let tpl = page.body_template.trim();
    if tpl.is_empty() {
        return Ok(());
    }
    let Some(meta) = plan.body_template.as_mut() else {
        return Ok(());
    };
    crate::body_vars::validate_template(tpl, &meta.key)?;
    meta.template = tpl.to_string();
    plan.body = crate::body_vars::resolve_template_owned(tpl, brand, &meta.vars);
    Ok(())
}

pub fn node_exists_enabled(menu: &EffectiveMenu, node_key: &str) -> bool {
    menu.doc
        .find_node(node_key)
        .map(|n| n.enabled && menu.doc.has_children(node_key))
        .unwrap_or(false)
}
