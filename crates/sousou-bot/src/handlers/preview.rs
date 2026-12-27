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

fn preview_bot_context(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    pinned_menu_id: Option<i64>,
) -> BotRuntimeContext {
    // 品牌不在这里解析（本函数保持同步）：各 preview_*/simulate_* 拿到 ctx 后统一
    // `ctx.brand = crate::menu::resolve_brand(&ctx).await;`（pinned 菜单优先，否则按绑定）。
    BotRuntimeContext {
        endpoint: BotEndpointConfig {
            token: "preview".to_string(),
            username: username.to_string(),
            profile_mode: BotProfileMode::FullAccess,
            companion_bot_username: None,
        },
        engine, group_prefixes: vec![], public_base_url, withdraw_min_cents: 0, payment,
        action_sessions: Arc::new(crate::actions::PendingActionSessions::new()),
        group_card_seen: Arc::new(dashmap::DashMap::new()),
        bot_id: 0, brand: crate::brand::Brand::default(), owner_tg_uid: None,
        env_bot_usernames: Vec::new(), pinned_menu_id, preview: true,
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn preview_bot_menu_root(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    display_name: &str,
    mode: &str,
    menu_id: Option<i64>,
) -> MenuRootPreview {
    let mut ctx = preview_bot_context(engine, payment, username, public_base_url, menu_id);
    ctx.brand = crate::menu::resolve_brand(&ctx).await;
    let menu_button = Some(ctx.brand.menu_button_text());
    let menu_mode = if mode == "draft" { crate::menu::MenuMode::Draft } else { crate::menu::MenuMode::Published };
    let effective = crate::menu::resolve_effective_menu(&ctx, menu_mode).await;
    let page = crate::menu::preview_root_page(&ctx, uid, menu_mode).await;
    let hint_text = crate::body_vars::resolve_template_owned(
        &effective.doc.start_hint_text, &ctx.brand, &std::collections::BTreeMap::new(),
    );
    let _ = display_name;
    MenuRootPreview {
        text: page.body.clone(),
        fixed_rows: Vec::new(),
        rows: preview_rows(page.rows),
        menu_button,
        hint_text,
        body_template: None,
        body_vars: Vec::new(),
    }
}

/// Standard dry-run page preview outcome (always returns a tagged protocol value,
/// never an HTTP 404 for an unfinished draft).
#[allow(clippy::too_many_arguments)]
pub async fn preview_bot_menu_page_outcome(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    display_name: &str,
    mode: &str,
    page_key: Option<&str>,
    runtime_inputs: &std::collections::BTreeMap<String, std::collections::BTreeMap<String, serde_json::Value>>,
    menu_id: Option<i64>,
) -> MenuPreviewOutcome {
    let mut ctx = preview_bot_context(engine, payment, username, public_base_url, menu_id);
    ctx.brand = crate::menu::resolve_brand(&ctx).await;
    let menu_mode = if mode == "draft" { crate::menu::MenuMode::Draft } else { crate::menu::MenuMode::Published };
    let effective = crate::menu::resolve_effective_menu(&ctx, menu_mode).await;
    let Some(page_id) = page_key.filter(|s| !s.is_empty()).map(str::to_string) else {
        return MenuPreviewOutcome::None { reason: Some("page_not_selected".into()) };
    };
    if !effective.doc.pages.contains_key(&sousou_core::ids::PageId::new(page_id.as_str())) {
        return MenuPreviewOutcome::None { reason: Some("page_not_found".into()) };
    }
    let catalog = crate::menu::catalog();
    let issues = effective.doc.validate(catalog);
    if !issues.is_empty() {
        return MenuPreviewOutcome::None { reason: Some("draft_invalid".into()) };
    }
    match crate::menu::v5_runtime::render_page_with_state(
        &ctx, &effective.doc, catalog, crate::menu::action_registry(), &page_id, uid, display_name,
        Some(uid), runtime_inputs,
    ).await {
        Ok(page) => MenuPreviewOutcome::Page { page: preview_page_view(&page), toast: None },
        Err(_) => MenuPreviewOutcome::None { reason: Some("page_unavailable".into()) },
    }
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
        O::Prompt(prompt) => MenuPreviewOutcome::Prompt { text: prompt.text, cancel_label: prompt.cancel_label },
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
#[allow(clippy::too_many_arguments)]
pub async fn preview_action_outcome(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    display_name: &str,
    mode: &str,
    action_id: &str,
    args: &str,
    page_id: Option<&str>,
    region_key: Option<&str>,
    extra_inputs: &std::collections::BTreeMap<String, serde_json::Value>,
    menu_id: Option<i64>,
) -> MenuPreviewOutcome {
    let mut ctx = preview_bot_context(engine, payment, username, public_base_url, menu_id);
    ctx.brand = crate::menu::resolve_brand(&ctx).await;
    let registry = crate::menu::action_registry();
    if !registry.contains(action_id) {
        return MenuPreviewOutcome::None { reason: Some("action_not_found".into()) };
    }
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
        ctx: &ctx, uid, display_name, chat_id: Some(uid), in_private_chat: true,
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
        let target_key = explicit_key.or_else(|| region_key.map(str::to_string));
        let menu_mode = if mode == "draft" { crate::menu::MenuMode::Draft } else { crate::menu::MenuMode::Published };
        let mut runtime_inputs = std::collections::BTreeMap::new();
        let mut allowed = false;
        if scope_name == "region" {
            if let Some(key) = target_key.clone() {
                runtime_inputs.insert(key, inputs.clone());
                allowed = true;
            }
        } else if let Some(pid) = page_id {
            runtime_inputs = crate::menu::v5_runtime::body_refresh_inputs(
                &ctx, pid, &inputs, menu_mode,
            ).await;
            allowed = inputs.is_empty() || !runtime_inputs.is_empty();
        }
        let page = match page_id {
            Some(pid) if allowed => {
                let effective = crate::menu::resolve_effective_menu(&ctx, menu_mode).await;
                let catalog = crate::menu::catalog();
                crate::menu::v5_runtime::render_page_with_state(
                    &ctx, &effective.doc, catalog, registry, pid, uid, display_name, Some(uid), &runtime_inputs,
                ).await.ok().map(|p| preview_page_view(&p))
            }
            _ => None,
        };
        return MenuPreviewOutcome::Refresh {
            text,
            scope: scope_name.to_string(),
            region_key: target_key,
            inputs,
            page,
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

fn preview_search_request(
    ctx: &BotRuntimeContext,
    uid: i64,
    raw_query: &str,
    cat: &str,
    vsub: &str,
    sort: &str,
    cursor: Option<String>,
    kind: &str,
    minor: bool,
) -> SearchRequest {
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

#[allow(clippy::too_many_arguments)]
pub async fn simulate_bot_message(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    display_name: &str,
    text: &str,
    menu_id: Option<i64>,
) -> Option<MenuPreviewPage> {
    let input = text.trim();
    if input.is_empty() { return None; }
    let mut ctx = preview_bot_context(engine, payment, username, public_base_url, menu_id);
    ctx.brand = crate::menu::resolve_brand(&ctx).await;
    if input.starts_with('/') {
        let name = command_head(input).trim_start_matches('/').to_ascii_lowercase();
        let spec = crate::commands::find_for_scope(&name, crate::commands::CommandScope::Private);
        let page = match spec.map(|s| s.target()) {
            Some(sousou_core::action::EntryTarget::Page { page_id }) => {
                crate::menu::render_menu_page(&ctx, uid, display_name, page_id.as_str(), None).await
                    .unwrap_or_else(|| PageView::new("", "该命令还没有配置页面。"))
            }
            Some(sousou_core::action::EntryTarget::Action { action_id }) => {
                match crate::actions::registry().execute(
                    action_id.as_str(),
                    &crate::actions::ActionEnv {
                        ctx: &ctx, uid, display_name, chat_id: Some(uid), in_private_chat: true,
                        page_id: None, button_id: None, origin_page_id: None, origin_region_key: None, message_id: None, reply_to_message_id: None, reply_to_user_id: None, moderation: None, reward: &PreviewReward, channel_ops: None,
                    },
                    crate::actions::ActionInput::empty(),
                ).await {
                    crate::actions::ActionOutcome::Page(p) => p,
                    _ => crate::menu::start_page_for(&ctx, uid).await,
                }
            }
            None => crate::menu::start_page_for(&ctx, uid).await,
        };
        return Some(preview_page_view(&page));
    }
    let req = preview_search_request(&ctx, uid, input, "all", "all", "rel", None, "all", false);
    let page = render_preview_search(&ctx, &req, &query_token(input)).await;
    Some(preview_page_view(&page))
}

#[allow(clippy::too_many_arguments)]
pub async fn simulate_bot_search_callback(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    text: &str,
    callback: &str,
    menu_id: Option<i64>,
) -> Option<MenuPreviewPage> {
    let input = text.trim();
    if input.is_empty() { return None; }
    let parsed = crate::result_views::search::parse_search_callback(callback)?;
    let mut ctx = preview_bot_context(engine, payment, username, public_base_url, menu_id);
    ctx.brand = crate::menu::resolve_brand(&ctx).await;
    let req = preview_search_request(
        &ctx, uid, input, parsed.cat, parsed.vsub, parsed.sort,
        parsed.cursor.map(str::to_string), parsed.kind, parsed.minor,
    );
    let page = render_preview_search(&ctx, &req, parsed.qid).await;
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
        let prompt = preview_action_outcome_from(crate::actions::ActionOutcome::Prompt(crate::actions::ActionPrompt {
            text: "请输入".into(),
            cancel_label: Some("取消".into()),
            session: sousou_core::action::PendingActionSession {
                action_id: sousou_core::ids::ActionId::new("wallet.withdraw.request"),
                step: "amount".into(), partial_inputs: Default::default(), prompt_message_id: 0, expires_at_unix_ms: 0,
            },
        }));
        let v = serde_json::to_value(prompt).unwrap();
        assert_eq!(v["kind"], "prompt");
        assert_eq!(v["text"], "请输入");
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
