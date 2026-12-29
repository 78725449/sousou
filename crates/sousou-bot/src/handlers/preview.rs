//! Admin menu/action preview (dry-run, read-only). No Telegram requests, no writes.

use super::*;

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuPreviewButton {
    pub text: String,
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callback: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub button_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row_index: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_inputs: Option<std::collections::BTreeMap<String, serde_json::Value>>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuPreviewVar {
    pub key: String,
    pub label: String,
    pub description: String,
    pub kind: &'static str,
    pub value: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuPreviewPage {
    pub text: String,
    pub rows: Vec<Vec<MenuPreviewButton>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_vars: Vec<MenuPreviewVar>,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MenuPreviewOutcome {
    Page {
        page: MenuPreviewPage,
        #[serde(skip_serializing_if = "Option::is_none")]
        toast: Option<String>,
    },
    Toast {
        text: String,
    },
    Prompt {
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        cancel_label: Option<String>,
    },
    Refresh {
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        scope: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        region_key: Option<String>,
        #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
        inputs: std::collections::BTreeMap<String, serde_json::Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        page: Option<MenuPreviewPage>,
    },
    None {
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}


#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuRootPreview {
    pub text: String,
    pub fixed_rows: Vec<Vec<MenuPreviewButton>>,
    pub rows: Vec<Vec<MenuPreviewButton>>,
    pub menu_button: Option<String>,
    pub hint_text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_vars: Vec<MenuPreviewVar>,
}

fn preview_button(b: &crate::page_view::ButtonSpec) -> MenuPreviewButton {
    use crate::page_view::ButtonKind as K;
    let (kind, url, callback) = match b.kind {
        K::Url => ("url".to_string(), Some(b.target.clone()), None),
        K::WebApp => ("webapp".to_string(), Some(b.target.clone()), None),
        K::Callback => ("callback".to_string(), None, Some(b.target.clone())),
        K::SwitchInline => ("inline".to_string(), None, None),
    };
    MenuPreviewButton {
        text: b.text.clone(),
        kind,
        url,
        callback,
        node_id: b.node_id,
        node_key: b.node_key.clone(),
        button_id: b.source_button_id.clone(),
        region_key: b.source_region_key.clone(),
        template_key: b.source_template_key.clone(),
        row_index: b.source_row_index,
        preview_action: b.preview_action.clone(),
        preview_inputs: b.preview_inputs.clone(),
    }
}

fn preview_rows(rows: Vec<Vec<crate::page_view::ButtonSpec>>) -> Vec<Vec<MenuPreviewButton>> {
    rows.iter().map(|row| row.iter().map(preview_button).collect()).collect()
}

fn preview_page_view(page: &PageView) -> MenuPreviewPage {
    let mut body_vars = Vec::new();
    if let Some(meta) = &page.body_template {
        body_vars = preview_var_list(&meta.vars);
    }
    MenuPreviewPage {
        text: page.text().to_string(),
        rows: preview_rows(page.rows.clone()),
        body_template: page.body_template.as_ref().map(|m| m.template.clone()),
        body_vars,
    }
}

fn preview_var_list(values: &std::collections::BTreeMap<String, String>) -> Vec<MenuPreviewVar> {
    let mut out = Vec::new();
    for spec in crate::body_vars::config_vars() {
        out.push(MenuPreviewVar {
            key: spec.key.clone(), label: spec.label.clone(), description: spec.description.clone(),
            kind: "config", value: String::new(),
        });
    }
    for spec in crate::body_vars::editor_dynamic_vars() {
        out.push(MenuPreviewVar {
            key: spec.key.clone(), label: spec.label.clone(), description: spec.description.clone(),
            kind: "dynamic", value: values.get(spec.key.as_str()).cloned().unwrap_or_default(),
        });
    }
    out
}

/// 预览/模拟请求（§5.3 T4：位置参数过多用 `XxxRequest` struct，不用 `#[allow]`）。
///
/// 同一份请求喂给 5 个入口：`preview_bot_menu_root` / `preview_bot_menu_page_outcome` /
/// `preview_action_outcome` / `simulate_bot_message` / `simulate_bot_search_callback`。
#[derive(Clone)]
pub struct PreviewRequest {
    pub engine: Arc<SearchEngine>,
    pub payment: Option<Arc<sousou_payments::PaymentService>>,
    /// 渲染身份：该菜单的第一个绑定 BOT，否则 env 首个 BOT，再否则占位名。
    pub username: String,
    pub public_base_url: Option<String>,
    pub uid: i64,
    pub display_name: String,
    /// `"draft"` | `"published"`（其余一律按 published）。
    pub mode: String,
    /// 固定渲染的菜单（= 品牌）；`None` 按该 BOT 的绑定解析。
    pub menu_id: Option<i64>,
}

impl PreviewRequest {
    fn menu_mode(&self) -> MenuMode {
        if self.mode == "draft" { MenuMode::Draft } else { MenuMode::Published }
    }
}

/// 预览上下文（同步）：品牌不在这里解析，由 [`preview_ctx`] 解析一次写入。
fn preview_context(req: &PreviewRequest) -> BotRuntimeContext {
    BotRuntimeContext {
        endpoint: BotEndpointConfig {
            token: "preview".to_string(),
            username: req.username.clone(),
            profile_mode: BotProfileMode::FullAccess,
            companion_bot_username: None,
        },
        engine: req.engine.clone(), group_prefixes: vec![],
        public_base_url: req.public_base_url.clone(), withdraw_min_cents: 0,
        payment: req.payment.clone(),
        group_card_seen: Arc::new(dashmap::DashMap::new()),
        bot_id: 0, brand: crate::brand::Brand::default(), owner_tg_uid: None,
        env_bot_usernames: Vec::new(), pinned_menu_id: req.menu_id, preview: true,
    }
}

/// 预览上下文：解析本 BOT 的品牌（`brand_resolve`，不再依赖 `menu::` 页面树）。
async fn preview_ctx(req: &PreviewRequest) -> BotRuntimeContext {
    let mut ctx = preview_context(req);
    ctx.brand = crate::brand_resolve::resolve_brand(&ctx).await;
    ctx
}

/// 菜单根预览（§13.3 新语义：不传 `command` 时渲染 `start_flow` 首步）。
pub async fn preview_bot_menu_root(req: PreviewRequest) -> MenuRootPreview {
    let ctx = preview_ctx(&req).await;
    let menu_button = Some(ctx.brand.menu_button_text());
    let hint_text = crate::brand_resolve::start_hint_text(&ctx).await;
    MenuRootPreview {
        text: String::new(),
        fixed_rows: Vec::new(),
        rows: Vec::new(),
        menu_button,
        hint_text,
        body_template: None,
        body_vars: Vec::new(),
    }
}

/// 命令某步的预览（§13.3：`menu_id` + `command` + `step?` → 渲染该步的屏幕）。
pub async fn preview_bot_command_step(
    req: PreviewRequest,
    command: &str,
    step_id: Option<&str>,
) -> MenuPreviewOutcome {
    let ctx = preview_ctx(&req).await;
    let engine = crate::commands::registry::engine()
        .expect("flow 注册表必须能构建（§6 约束 1）");
    let Some(spec) = engine.resolve_in_scope(sousou_core::flow::EntryScope::Bot, command) else {
        return MenuPreviewOutcome::None { reason: Some("command_not_found".into()) };
    };
    let Some(flow) = engine.flow_for_command(&spec.name) else {
        return MenuPreviewOutcome::None { reason: Some("flow_not_found".into()) };
    };
    let step = match step_id.filter(|s| !s.trim().is_empty()) {
        Some(id) => flow.steps.iter().find(|s| s.id() == id),
        None => flow.steps.first(),
    };
    let Some(step) = step else {
        return MenuPreviewOutcome::None { reason: Some("step_not_found".into()) };
    };
    let copy = engine.copy_for(&spec.name).and_then(|c| c.steps.get(step.id()));
    let mut rows: Vec<Vec<MenuPreviewButton>> = Vec::new();
    if let sousou_core::flow::FlowStep::Show(show) = step {
        for b in &show.buttons {
            rows.push(vec![MenuPreviewButton {
                text: b.label.clone(),
                kind: "callback".into(),
                url: match &b.binding {
                    sousou_core::flow::ButtonBinding::Url { url } => Some(url.clone()),
                    _ => None,
                },
                callback: match &b.binding {
                    sousou_core::flow::ButtonBinding::Command { command } => Some(format!("c:{command}")),
                    _ => None,
                },
                node_id: None, node_key: None,
                button_id: Some(b.id.clone()),
                region_key: None, template_key: None, row_index: None,
                preview_action: None, preview_inputs: None,
            }]);
        }
    }
    let page = MenuPreviewPage {
        text: copy.map(|c| {
            if c.prompt.trim().is_empty() { c.title.clone() } else { c.prompt.clone() }
        }).unwrap_or_default(),
        rows,
        body_template: None,
        body_vars: Vec::new(),
    };
    let _ = ctx;
    MenuPreviewOutcome::Page { page, toast: None }
}

fn preview_action_outcome_from(outcome: crate::actions::ActionOutcome) -> MenuPreviewOutcome {
    use crate::actions::ActionOutcome as O;
    match outcome {
        O::Page(page) => MenuPreviewOutcome::Page { page: preview_page_view(&page), toast: None },
        O::ToastThenPage { text, page } => MenuPreviewOutcome::Page { page: preview_page_view(&page), toast: Some(text) },
        O::Toast { text } | O::Text(text) => MenuPreviewOutcome::Toast { text },
        O::EditText(text) => MenuPreviewOutcome::Toast { text },
        O::EditPromptText { text, .. } | O::PrivateText { text, .. } => MenuPreviewOutcome::Toast { text },
        O::Url { url, message } => MenuPreviewOutcome::Toast { text: message.unwrap_or_else(|| format!("预览：将打开 {url}")) },
        O::Data { rows, .. } => MenuPreviewOutcome::Toast { text: format!("查询完成：{} 条结果。", rows.len()) },
        O::Refresh { text, scope, inputs, .. } => {
            let (scope_name, region_key) = match scope {
                crate::actions::RefreshScope::Body => ("body".to_string(), None),
                crate::actions::RefreshScope::Region(key) => ("region".to_string(), key),
            };
            MenuPreviewOutcome::Refresh { text, scope: scope_name, region_key, inputs, page: None }
        }
        O::Ack => MenuPreviewOutcome::None { reason: Some("ack".into()) },
    }
}

/// Unified dry-run action preview: executes the registered action with its own
/// input defaults in preview mode and maps the neutral outcome to a page, if any.
pub async fn preview_action_outcome(
    req: PreviewRequest,
    action_id: &str,
    args: &str,
    page_id: Option<&str>,
    region_key: Option<&str>,
    extra_inputs: &std::collections::BTreeMap<String, serde_json::Value>,
) -> MenuPreviewOutcome {
    let registry = crate::compose::registry();
    if !registry.contains(action_id) {
        return MenuPreviewOutcome::None { reason: Some("action_not_found".into()) };
    }
    let ctx = preview_ctx(&req).await;
    let mut input = crate::actions::ActionInput::empty();
    if !args.trim().is_empty() {
        for pair in args.split('&') {
            if let Some((k, v)) = pair.split_once('=') {
                if let Ok(n) = v.parse::<i64>() { input = input.with(k, n); }
                else if let Ok(b) = v.parse::<bool>() { input = input.with(k, b); }
                else { input = input.with(k, v.to_string()); }
            }
        }
    }
    for (k, v) in extra_inputs {
        input = input.with(k.clone(), v.clone());
    }
    let reward = PreviewReward;
    let env = crate::actions::ActionEnv {
        ctx: &ctx, uid: req.uid, display_name: &req.display_name, chat_id: Some(req.uid), in_private_chat: true,
        page_id, button_id: None, origin_page_id: page_id, origin_region_key: region_key,
        message_id: None, reply_to_message_id: None, reply_to_user_id: None,
        moderation: None, reward: &reward, channel_ops: None,
    };
    let outcome = registry.execute(action_id, &env, input).await;
    if let crate::actions::ActionOutcome::Refresh { scope, inputs, text } = outcome {
        let (scope_name, explicit_key) = match &scope {
            crate::actions::RefreshScope::Body => ("body", None),
            crate::actions::RefreshScope::Region(key) => ("region", key.clone()),
        };
        // 旧模型按 MenuDoc 页面重渲结果区；页面已删（§11 步骤 6），只回刷新参数。
        return MenuPreviewOutcome::Refresh {
            text,
            scope: scope_name.to_string(),
            region_key: explicit_key.or_else(|| region_key.map(str::to_string)),
            inputs,
            page: None,
        };
    }
    preview_action_outcome_from(outcome)
}

struct PreviewReward;
#[async_trait::async_trait]
impl crate::actions::RewardCheckPort for PreviewReward {
    async fn user_display_name(&self, _uid: i64) -> Option<String> { None }
    async fn user_bio(&self, _uid: i64) -> Option<String> { None }
    async fn channel_member(&self, _channel: &str, _uid: i64) -> Option<bool> { None }
}

/// `preview_search_request` 的筛选入参（§5.3 T4：9 个位置参数收 struct）。
struct PreviewSearchArgs<'a> {
    uid: i64,
    raw_query: &'a str,
    cat: &'a str,
    vsub: &'a str,
    sort: &'a str,
    cursor: Option<String>,
    kind: &'a str,
    minor: bool,
}

fn preview_search_request(ctx: &BotRuntimeContext, args: PreviewSearchArgs<'_>) -> SearchRequest {
    let PreviewSearchArgs { uid, raw_query, cat, vsub, sort, cursor, kind, minor } = args;
    let (branch_filter, kind_from_legacy) = match cat {
        "" | "all" => (None, None),
        "video" => (Some("content".to_string()), Some("video")),
        other => (Some(other.to_string()), None),
    };
    let kind_eff: &str = if !kind.is_empty() && kind != "all" { kind } else { kind_from_legacy.unwrap_or("") };
    let mut facets = std::collections::BTreeMap::new();
    if !kind_eff.is_empty() { facets.insert("kind".to_string(), kind_eff.to_string()); }
    let parsed_vsub = VideoSubFilter::from_code(vsub);
    let declared = sousou_algo::vertical::current().quick_filters().iter().any(|(c, _)| *c == vsub);
    let video_filter = if vsub == "all" || parsed_vsub.code() == vsub || declared { parsed_vsub } else { VideoSubFilter::All };
    // U-9：page_size（BOT_PAGE_SIZE）/ bot_profile / bot_username 由 for_bot 统一给出；
    // 预览特有的筛选、入口类型与身份来源在这里覆写。
    SearchRequest {
        category_filter: DocKind::from_str_lossy(cat),
        branch_filter, video_filter, facets, minor_filter: minor,
        sort_mode: SortMode::from_code(sort), cursor,
        record_search_log: false,
        entry_kind: EntryKind::AdminPreview.as_str().to_string(),
        identity_source: IdentitySource::SystemPreview.as_str().to_string(),
        ..SearchRequest::for_bot(
            raw_query,
            if uid > 0 { Some(uid) } else { None },
            None,
            ctx.endpoint.profile_mode,
            ctx.endpoint.username.clone(),
        )
    }
}

async fn render_preview_search(ctx: &BotRuntimeContext, req: &SearchRequest, qid: &str) -> PageView {
    match ctx.engine.search(req.clone()).await {
        Ok(resp) => render_search_page(&resp, req, qid, None, None, PageContext::Private),
        Err(SousouError::SafetyBlocked(_)) => PageView::new("", "⛔ 查询包含平台违禁红线词汇，已拦截。")
,
        Err(e) => PageView::new("", format!("搜索暂时不可用：{}", html_escape(&e.to_string())))
,
    }
}

pub async fn simulate_bot_message(req: PreviewRequest, text: &str) -> Option<MenuPreviewPage> {
    let input = text.trim();
    if input.is_empty() { return None; }
    let ctx = preview_ctx(&req).await;
    if input.starts_with('/') {
        let name = command_head(input).trim_start_matches('/').to_ascii_lowercase();
        let engine = crate::commands::registry::engine()
            .expect("flow 注册表必须能构建（§6 约束 1）");
        let Some(spec) = engine.resolve_in_scope(sousou_core::flow::EntryScope::Bot, &name) else {
            return Some(MenuPreviewPage { text: String::new(), rows: Vec::new(), body_template: None, body_vars: Vec::new() });
        };
        let copy = engine.copy_for(&spec.name).and_then(|c| {
            engine
                .flow_for_command(&spec.name)
                .and_then(|f| f.steps.first())
                .and_then(|s| c.steps.get(s.id()))
        });
        let page = MenuPreviewPage {
            text: copy.map(|c| if c.prompt.trim().is_empty() { c.title.clone() } else { c.prompt.clone() })
                .unwrap_or_default(),
            rows: Vec::new(),
            body_template: None,
            body_vars: Vec::new(),
        };
        let _ = ctx;
        return Some(page);
    }
    let search = preview_search_request(&ctx, PreviewSearchArgs {
        uid: req.uid, raw_query: input, cat: "all", vsub: "all", sort: "rel", cursor: None,
        kind: "all", minor: false,
    });
    let page = render_preview_search(&ctx, &search, &query_token(input)).await;
    Some(preview_page_view(&page))
}

pub async fn simulate_bot_search_callback(
    req: PreviewRequest,
    text: &str,
    callback: &str,
) -> Option<MenuPreviewPage> {
    let input = text.trim();
    if input.is_empty() { return None; }
    let parsed = crate::result_views::search::parse_search_callback(callback)?;
    let ctx = preview_ctx(&req).await;
    let search = preview_search_request(&ctx, PreviewSearchArgs {
        uid: req.uid, raw_query: input, cat: parsed.cat, vsub: parsed.vsub, sort: parsed.sort,
        cursor: parsed.cursor.map(str::to_string), kind: parsed.kind, minor: parsed.minor,
    });
    let page = render_preview_search(&ctx, &search, parsed.qid).await;
    Some(preview_page_view(&page))
}


#[cfg(test)]
mod preview_contract_tests {
    use super::*;

    #[test]
    fn dry_run_outcomes_serialize_to_standard_tagged_kinds() {
        let toast = preview_action_outcome_from(crate::actions::ActionOutcome::Toast { text: "ok".into() });
        let v = serde_json::to_value(toast).unwrap();
        assert_eq!(v["kind"], "toast");
        let refresh = preview_action_outcome_from(crate::actions::ActionOutcome::Refresh { scope: crate::actions::RefreshScope::Body, inputs: Default::default(), text: None });
        let refresh_json = serde_json::to_value(refresh).unwrap();
        assert_eq!(refresh_json["kind"], "refresh");
        assert_eq!(refresh_json["scope"], "body");
        let none = preview_action_outcome_from(crate::actions::ActionOutcome::Ack);
        assert_eq!(serde_json::to_value(none).unwrap()["kind"], "none");
        let page = preview_action_outcome_from(crate::actions::ActionOutcome::Page(PageView::new("", "x")));
        assert_eq!(serde_json::to_value(page).unwrap()["kind"], "page");
    }
}
