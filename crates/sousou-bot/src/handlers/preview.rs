//! 菜单 / 能力页预览与 Bot 模拟器模块。
//! 从 handlers.rs 按预览用例纵切，不执行真实副作用。

use super::*;
use crate::menu::surface_bot::SurfaceAdapter;

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuPreviewButton {
    pub text: String,
    /// url | webapp | callback | inline | other
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callback: Option<String>,
    /// v3 stable node key：仅菜单树按钮写入；功能页内部按钮为 None。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node_key: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuPreviewVar {
    pub key: String,
    pub label: String,
    pub description: String,
    /// `config` = 品牌配置变量；`dynamic` = 页面实时数据变量。
    pub kind: &'static str,
    pub value: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuPreviewPage {
    pub text: String,
    pub rows: Vec<Vec<MenuPreviewButton>>,
    /// 当前生效的正文模板（节点覆盖优先，否则为默认模板）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template: Option<String>,
    /// 内置默认正文模板。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template_default: Option<String>,
    /// 模板 key（submenu / hot_keywords / 各 builtin page key …）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template_key: Option<String>,
    /// 当前页面可用变量（配置 + 动态）及其实时渲染值。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_vars: Vec<MenuPreviewVar>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuRootPreview {
    pub text: String,
    /// 兼容字段：根菜单不再拼接固定入口行，恒为空。
    pub fixed_rows: Vec<Vec<MenuPreviewButton>>,
    /// 与 Telegram 完全一致的根菜单键盘（由 start_page 真实渲染）。
    pub rows: Vec<Vec<MenuPreviewButton>>,
    /// 聊天底部常驻菜单按钮文案（仅在配置了 https public_base_url 时存在）。
    pub menu_button: Option<String>,
    /// /start 第二条消息（输入框提示语）的真实文案。
    pub hint_text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template_default: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body_template_key: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub body_vars: Vec<MenuPreviewVar>,
}

fn preview_var_list(
    template_key: &str,
    brand: &crate::brand::Brand,
    values: &std::collections::BTreeMap<String, String>,
) -> Vec<MenuPreviewVar> {
    let mut out = Vec::new();
    for spec in crate::body_vars::CONFIG_VARS {
        out.push(MenuPreviewVar {
            key: spec.key.to_string(),
            label: spec.label.to_string(),
            description: spec.description.to_string(),
            kind: "config",
            value: crate::body_vars::config_value(spec.key, brand).unwrap_or_default(),
        });
    }
    for spec in crate::body_vars::dynamic_vars_for(template_key) {
        out.push(MenuPreviewVar {
            key: spec.key.to_string(),
            label: spec.label.to_string(),
            description: spec.description.to_string(),
            kind: "dynamic",
            value: values.get(spec.key).cloned().unwrap_or_default(),
        });
    }
    out
}

fn preview_page_view(page: &PageView, brand: &crate::brand::Brand) -> MenuPreviewPage {
    let mut out = MenuPreviewPage {
        text: page.text().to_string(),
        rows: preview_rows(page.rows.clone()),
        body_template: None,
        body_template_default: None,
        body_template_key: None,
        body_vars: Vec::new(),
    };
    if let Some(meta) = &page.body_template {
        out.body_template = Some(meta.template.clone());
        out.body_template_default = Some(meta.default_template.clone());
        out.body_template_key = Some(meta.key.clone());
        out.body_vars = preview_var_list(&meta.key, brand, &meta.vars);
    }
    out
}

fn preview_button(b: &crate::page_view::ButtonSpec) -> MenuPreviewButton {
    use crate::page_view::ButtonKind as K;
    let (kind, url, callback) = match b.kind {
        K::Url => ("url".to_string(), Some(b.target.clone()), None),
        K::WebApp => ("webapp".to_string(), Some(b.target.clone()), None),
        K::Callback => ("callback".to_string(), None, Some(b.target.clone())),
        K::SwitchInline => ("inline".to_string(), None, None),
    };
    MenuPreviewButton { text: b.text.clone(), kind, url, callback, node_id: b.node_id, node_key: b.node_key.clone() }
}

fn preview_rows(rows: Vec<Vec<crate::page_view::ButtonSpec>>) -> Vec<Vec<MenuPreviewButton>> {
    rows.iter()
        .map(|row| row.iter().map(preview_button).collect())
        .collect()
}

/// 提现输入处理：`金额 地址`（如 `10 T...` 或 `10 UQ...`），仅私聊 PendingInput 触发。

fn preview_bot_context(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    brand: crate::brand::Brand,
) -> BotRuntimeContext {
    BotRuntimeContext {
        endpoint: BotEndpointConfig {
            token: "preview".to_string(),
            username: username.to_string(),
            profile_mode: BotProfileMode::FullAccess,
            companion_bot_username: None,
        },
        engine,
        group_prefixes: vec![],
        public_base_url,
        withdraw_min_cents: 0,
        payment,
        inputs: Arc::new(PendingInputs::new()),
        group_card_seen: Arc::new(dashmap::DashMap::new()),
        bot_id: 0,
        brand,
        owner_tg_uid: None,
        env_bot_usernames: Vec::new(),
        preview: true,
    }
}

/// Admin preview: ???? /start ????v3?????????
pub async fn preview_menu_root(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    display_name: &str,
) -> MenuRootPreview {
    preview_bot_menu_root(
        engine, payment, username, public_base_url, uid, display_name, "published",
    )
    .await
}

/// 能力页面的真实预览分发（只做渲染，不执行副作用）。
pub async fn capability_preview_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
    capability: &str,
    args: &str,
) -> Option<PageView> {
    if let Some(page) = crate::capabilities::planned_page(capability) {
        return Some(page);
    }
    let arg = args.trim();
    let page = match capability {
        "nav.start" => crate::menu::start_page_for(ctx, uid).await,
        "hot.window" => crate::pages::render_hot_page(ctx, HotWindow::from_code(arg).unwrap_or(HotWindow::DEFAULT)).await,
        "discover.categories" => crate::pages::render_discover_categories(ctx, uid, 0).await,
        "ads.keyword_price" => {
            if arg.is_empty() {
                crate::pages::render_keyword_ad_home(ctx).await
            } else {
                crate::pages::render_keyword_rank_page(ctx, uid, arg).await
            }
        }
        "ranking.overview" => crate::pages::render_rank_overview(ctx).await,
        "ranking.board" => {
            crate::pages::render_rank_board(ctx, if arg.is_empty() { "newcomer" } else { arg }).await
        }
        "me.overview" => crate::pages::render_me_overview(ctx, uid, display_name).await,
        "me.marketing" => crate::pages::render_me_marketing(ctx, uid).await,
        "me.billing" => crate::pages::render_me_bills(ctx, uid).await,
        "me.recharge" => match arg {
            "usdt" => crate::pages::render_me_usdt(ctx),
            _ => crate::pages::render_me_recharge("a:nav.start"),
        },
        "me.invite" => crate::pages::render_me_invite(ctx, uid, "a:nav.start").await,
        "me.growth" => crate::pages::render_me_growth(ctx, uid).await,
        "me.report" => crate::pages::render_me_report(ctx, uid).await,
        "me.recall" => crate::pages::render_me_recall(ctx, uid).await,
        "me.assets" => {
            crate::pages::render_me_assets(ctx, uid, if arg == "channel" { "channel" } else { "group" }).await
        }
        "bot.clone" => crate::pages::render_me_clone_bot(ctx),
        "help.home" => crate::pages::render_help_home(ctx).await,
        "help.search" => crate::pages::render_help_search(ctx).await,
        "help.index" => crate::pages::render_help_index(ctx),
        "help.admin" => crate::pages::render_help_admin(),
        "help.growth" => crate::pages::render_help_growth(ctx),
        "help.commands" => crate::pages::render_help_commands(ctx),
        "help.announce" => crate::pages::render_help_announce(ctx),
        "earn.home" => crate::pages::render_earn_home(ctx, uid).await,
        "earn.invite" => crate::pages::render_earn_share(ctx, uid, "a:nav.start").await,
        "earn.badge" => crate::pages::render_earn_badge(ctx),
        "earn.bio" => crate::pages::render_earn_bio(ctx),
        "earn.follow" => crate::pages::render_earn_follow(ctx, uid).await,
        "wallet.withdraw" => crate::pages::render_wallet_withdraw(ctx, uid).await,
        "ads.center" => crate::pages::render_ads_center(ctx, uid, arg).await,
        _ => {
            let meta = crate::capabilities::find(capability)?;
            let status = if crate::capabilities::planned_page(capability).is_some() { "Planned" } else { "Ready" };
            let text = format!(
                "⚙️ <b>{}</b>\n\n能力 ID：<code>{}</code>\n状态：{} · 分组：{}\n\n该能力为动作型，点击后直接执行对应操作，无独立页面。",
                html_escape(meta.title),
                html_escape(meta.id),
                status,
                html_escape(meta.group),
            );
            return Some(
                PageView::new("", text)
                    .with_capability(meta.id)
                    .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
            );
        }
    };
    Some(page)
}

/// Admin preview: 直接按能力 id + 参数渲染真实页面（用于编排页模拟点击）。
pub async fn preview_capability(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    display_name: &str,
    capability: &str,
    args: &str,
) -> Option<MenuPreviewPage> {
    let brand = crate::brand::load(&engine).await;
    let ctx = preview_bot_context(engine, payment, username, public_base_url, brand);
    let page = capability_preview_page(&ctx, uid, display_name, capability, args).await?;
    Some(preview_page_view(&page, &ctx.brand))
}

/// 编排页模拟器：用与线上 Bot 相同的 PageView 渲染器/搜索引擎处理一条命令或关键词消息。
/// 只读、无副作用（不发送 Telegram 请求、不记搜索日志）；供后台手机模拟「发送消息」。
/// 模拟器搜索请求构造（唯一实现）：与真实 Bot 使用同一 SearchRequest 字段语义。
#[allow(clippy::too_many_arguments)]
/// v3 menu preview root for a chosen system bot and draft/published mode. No traffic, no Telegram.
pub async fn preview_bot_menu_root(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    _display_name: &str,
    mode: &str,
) -> MenuRootPreview {
    let brand = crate::brand::load(&engine).await;
    let menu_button = Some(brand.menu_button_text());
    let ctx = preview_bot_context(engine, payment, username, public_base_url, brand);
    let menu_mode = if mode == "draft" {
        crate::menu::resolver::MenuMode::Draft
    } else {
        crate::menu::resolver::MenuMode::Published
    };
    let effective = crate::menu::resolver::resolve_effective_menu(&ctx, menu_mode).await;
    let page = crate::menu::surface_bot::render_root(&ctx, uid, &effective);
    let (_, hint_tpl) = crate::menu::start_hint_templates_for(&effective.doc);
    let hint_text = crate::body_vars::resolve_template_owned(
        &hint_tpl,
        &ctx.brand,
        &std::collections::BTreeMap::new(),
    );
    let (effective_tpl, default_tpl, body_vars) = if let Some(meta) = &page.body_template {
        (
            meta.template.clone(),
            meta.default_template.clone(),
            preview_var_list(&meta.key, &ctx.brand, &meta.vars),
        )
    } else {
        (
            crate::body_vars::default_template("root").unwrap_or_default().to_string(),
            crate::body_vars::default_template("root").unwrap_or_default().to_string(),
            preview_var_list("root", &ctx.brand, &std::collections::BTreeMap::new()),
        )
    };
    MenuRootPreview {
        text: page.body.clone(),
        fixed_rows: Vec::new(),
        rows: preview_rows(page.rows),
        menu_button,
        hint_text,
        body_template: Some(effective_tpl),
        body_template_default: Some(default_tpl),
        body_template_key: Some("root".to_string()),
        body_vars,
    }
}

/// v3 menu preview for a selected node/page (draft or published). Read-only capture.
pub async fn preview_bot_menu_page(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    display_name: &str,
    mode: &str,
    node_key: Option<&str>,
    page_key: Option<&str>,
) -> Option<MenuPreviewPage> {
    let brand = crate::brand::load(&engine).await;
    let ctx = preview_bot_context(engine, payment, username, public_base_url, brand.clone());
    let menu_mode = if mode == "draft" {
        crate::menu::resolver::MenuMode::Draft
    } else {
        crate::menu::resolver::MenuMode::Published
    };
    let effective = crate::menu::resolver::resolve_effective_menu(&ctx, menu_mode).await;

    let page = if let Some(pk) = page_key.filter(|k| !k.is_empty()) {
        if pk == "root" {
            crate::menu::surface_bot::render_root(&ctx, uid, &effective)
        } else if node_key_from_internal_page(pk).is_some() {
            crate::menu::surface_bot::render_internal_page(&ctx, uid, &effective, pk)
        } else {
            let module = pk.split('.').next().unwrap_or("").to_string();
            match crate::menu::registry::find_module(&module) {
                Some(m) => {
                    let cx = crate::menu::registry::ModuleContext {
                        ctx: ctx.clone(),
                        uid,
                        display_name: display_name.to_string(),
                    };
                    match m.render_page(&cx, pk, &serde_json::Value::Null).await {
                        Ok(mut plan) => {
                            if let Err(e) = crate::menu::surface_bot::apply_page_body_override(
                                &mut plan, &effective.doc, pk, &ctx.brand,
                            ) {
                                tracing::warn!("menu page {pk} body template invalid: {e}");
                            }
                            crate::menu::surface_bot::BotSurfaceAdapter.render(&plan)
                        }
                        Err(_) => crate::menu::surface_bot::render_root(&ctx, uid, &effective),
                    }
                }
                None => crate::menu::surface_bot::render_root(&ctx, uid, &effective),
            }
        }
    } else if let Some(nk) = node_key.filter(|k| !k.is_empty()) {
        let node = effective.doc.find_node(nk)?;
        if effective.doc.has_children(nk) {
            crate::menu::surface_bot::render_internal_page(&ctx, uid, &effective, &internal_page_key(nk))
        } else if let Some(action) = effective.doc.node_action(node) {
            match action.verb {
                ActionVerb::OpenPage => match crate::menu::registry::find_module(&action.module_key) {
                    Some(m) => {
                        let cx = crate::menu::registry::ModuleContext {
                            ctx: ctx.clone(),
                            uid,
                            display_name: display_name.to_string(),
                        };
                        match m.render_page(&cx, &action.target, &action.params).await {
                            Ok(mut plan) => {
                                if let Err(e) = crate::menu::surface_bot::apply_page_body_override(
                                    &mut plan, &effective.doc, &action.target, &ctx.brand,
                                ) {
                                    tracing::warn!("menu page {} body template invalid: {e}", action.target);
                                }
                                crate::menu::surface_bot::BotSurfaceAdapter.render(&plan)
                            }
                            Err(_) => crate::menu::surface_bot::render_root(&ctx, uid, &effective),
                        }
                    }
                    None => crate::menu::surface_bot::render_root(&ctx, uid, &effective),
                },
                ActionVerb::Run => {
                    let args = action.target_args().join(":");
                    capability_preview_page(&ctx, uid, display_name, &action.target, &args)
                        .await
                        .unwrap_or_else(|| crate::menu::surface_bot::render_root(&ctx, uid, &effective))
                }
                _ => crate::menu::surface_bot::render_root(&ctx, uid, &effective),
            }
        } else {
            crate::menu::surface_bot::render_root(&ctx, uid, &effective)
        }
    } else {
        crate::menu::surface_bot::render_root(&ctx, uid, &effective)
    };

    Some(preview_page_view(&page, &ctx.brand))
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
    let kind_eff: &str = if !kind.is_empty() && kind != "all" {
        kind
    } else {
        kind_from_legacy.unwrap_or("")
    };
    let mut facets = std::collections::BTreeMap::new();
    if !kind_eff.is_empty() {
        facets.insert("kind".to_string(), kind_eff.to_string());
    }
    let parsed_vsub = VideoSubFilter::from_code(vsub);
    let declared = sousou_algo::vertical::current()
        .quick_filters()
        .iter()
        .any(|(c, _)| *c == vsub);
    let video_filter = if vsub == "all" || parsed_vsub.code() == vsub || declared {
        parsed_vsub
    } else {
        VideoSubFilter::All
    };
    SearchRequest {
        raw_query: raw_query.to_string(),
        category_filter: DocKind::from_str_lossy(cat),
        branch_filter,
        video_filter,
        facets,
        minor_filter: minor,
        sort_mode: SortMode::from_code(sort),
        cursor,
        page_size: 8,
        tg_user_id: if uid > 0 { Some(uid) } else { None },
        source_group_id: None,
        bot_profile: ctx.endpoint.profile_mode,
        bot_username: ctx.endpoint.username.clone(),
        explain: false,
        record_search_log: false,
        search_task_id: None,
        entry_kind: EntryKind::AdminPreview.as_str().to_string(),
        traffic_token: None,
        identity_source: IdentitySource::SystemPreview.as_str().to_string(),
    }
}

async fn render_preview_search(ctx: &BotRuntimeContext, req: &SearchRequest, qid: &str) -> PageView {
    match ctx.engine.search(req.clone()).await {
        Ok(resp) => render_search_page(&resp, req, qid, None, None, PageContext::Private),
        Err(SousouError::SafetyBlocked(_)) => PageView::new("", "⛔ 查询包含平台违禁红线词汇，已拦截。")
            .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
        Err(e) => PageView::new("", format!("搜索暂时不可用：{}", html_escape(&e.to_string())))
            .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
    }
}

pub async fn simulate_bot_message(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    display_name: &str,
    text: &str,
) -> Option<MenuPreviewPage> {
    let input = text.trim();
    if input.is_empty() {
        return None;
    }
    let brand = crate::brand::load(&engine).await;
    let ctx = preview_bot_context(engine, payment, username, public_base_url, brand);
    // ReplyKeyboardMarkup 按钮文案：与线上 Bot 一样按普通消息文本路由。
    if let Some(capability) = reply_keyboard_action(input) {
        let page = match capability {
            "nav.start" => start_page_for(&ctx, uid).await,
            "discover.categories" => render_discover_categories(&ctx, uid, 0).await,
            "me.overview" => render_me_overview(&ctx, uid, display_name).await,
            _ => start_page_for(&ctx, uid).await,
        };
        return Some(preview_page_view(&page, &ctx.brand));
    }
    if input.starts_with('/') {
        let name = command_head(input).trim_start_matches('/').to_ascii_lowercase();
        let home = || {
            PageView::new("", "该命令暂时没有可预览页面。")
                .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]])
        };
        let page = match name.as_str() {
            "start" => start_page_for(&ctx, uid).await,
            "key" => {
                let arg = command_args(input, "/key").unwrap_or("").trim();
                if arg.is_empty() {
                    render_keyword_ad_home(&ctx).await
                } else {
                    render_keyword_rank_page(&ctx, uid, arg).await
                }
            },
            "help" => render_help_home(&ctx).await,
            "cancel" => PageView::new("", "当前没有可取消的操作。")
                .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
            _ => match crate::commands::find(&name) {
                Some(spec) => {
                    if let Some(page) = crate::capabilities::planned_page(spec.capability) {
                        page
                    } else if let Some(page) =
                        capability_preview_page(&ctx, uid, display_name, spec.capability, "").await
                    {
                        page
                    } else {
                        home()
                    }
                }
                None => PageView::new(
                    "",
                    "未识别的命令，发送 /start 查看菜单或直接发送关键词搜索。",
                )
                .with_rows(vec![vec![crate::page_view::ButtonSpec::callback("🏠 首页", "a:nav.start")]]),
            },
        };
        return Some(preview_page_view(&page, &ctx.brand));
    }

    // 关键词搜索：与 Bot 私聊搜索同一 SearchEngine + render_search_page。
    let req = preview_search_request(&ctx, uid, input, "all", "all", "rel", None, "all", false);
    let page = render_preview_search(&ctx, &req, &query_token(input)).await;
    Some(preview_page_view(&page, &ctx.brand))
}

/// 编排页/模拟器：按真实 `s:` 回调状态（分类/筛选/排序/分页）重渲染搜索结果页（只读，无副作用）。
pub async fn simulate_bot_search_callback(
    engine: Arc<SearchEngine>,
    payment: Option<Arc<sousou_payments::PaymentService>>,
    username: &str,
    public_base_url: Option<String>,
    uid: i64,
    text: &str,
    callback: &str,
) -> Option<MenuPreviewPage> {
    let input = text.trim();
    if input.is_empty() {
        return None;
    }
    let parsed = crate::render::parse_search_callback(callback)?;
    let brand = crate::brand::load(&engine).await;
    let ctx = preview_bot_context(engine, payment, username, public_base_url, brand);
    let req = preview_search_request(
        &ctx,
        uid,
        input,
        parsed.cat,
        parsed.vsub,
        parsed.sort,
        parsed.cursor.map(str::to_string),
        parsed.kind,
        parsed.minor,
    );
    let page = render_preview_search(&ctx, &req, parsed.qid).await;
    Some(preview_page_view(&page, &ctx.brand))
}
