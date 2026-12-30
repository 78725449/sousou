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
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct MenuPreviewPage {
    pub text: String,
    pub rows: Vec<Vec<MenuPreviewButton>>,
}

/// `GET /api/admin/menu-preview` 的返回形状（§13.3）：`{kind: "page", page}` 或 `{kind: "none", reason?}`。
/// 旧的 `Notice` / `Prompt` / `Refresh` 变体随 `preview_action_outcome` 一起删了（2026-12-30）。
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MenuPreviewOutcome {
    Page { page: MenuPreviewPage },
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
}

fn preview_button(b: &crate::page_view::ButtonSpec) -> MenuPreviewButton {
    use crate::page_view::ButtonKind as K;
    let (kind, url, callback) = match b.kind {
        K::Url => ("url".to_string(), Some(b.target.clone()), None),
        K::WebApp => ("webapp".to_string(), Some(b.target.clone()), None),
        K::Callback => ("callback".to_string(), None, Some(b.target.clone())),
        K::SwitchInline => ("inline".to_string(), None, None),
    };
    MenuPreviewButton { text: b.text.clone(), kind, url, callback }
}

fn preview_rows(rows: Vec<Vec<crate::page_view::ButtonSpec>>) -> Vec<Vec<MenuPreviewButton>> {
    rows.iter().map(|row| row.iter().map(preview_button).collect()).collect()
}

fn preview_page_view(page: &PageView) -> MenuPreviewPage {
    MenuPreviewPage {
        text: page.text().to_string(),
        rows: preview_rows(page.rows.clone()),
    }
}

/// 预览/模拟请求（§5.3 T4：位置参数过多用 `XxxRequest` struct，不用 `#[allow]`）。
///
/// 同一份请求喂给 5 个入口：`preview_bot_menu_root` / `preview_bot_menu_page_outcome` /
/// `simulate_bot_message` / `simulate_bot_search_callback`。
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
    }
}

/// 命令某步的预览（§13.3：`menu_id` + `command` + `step?` → 渲染该步的屏幕）。
///
/// `scope` 决定按哪个对象查命令（同一名字可以在群组 / 频道各有一条，如 `/config`）；
/// 不传 = `bot`（BOT 私聊）。编排页的三个对象选择器就是靠它把手机预览对上号。
pub async fn preview_bot_command_step(
    req: PreviewRequest,
    scope: sousou_core::flow::EntryScope,
    command: &str,
    step_id: Option<&str>,
) -> MenuPreviewOutcome {
    let ctx = preview_ctx(&req).await;
    let engine = crate::commands::registry::engine()
        .expect("flow 注册表必须能构建（§6 约束 1）");
    let Some(spec) = engine.resolve_in_scope(scope, command) else {
        return MenuPreviewOutcome::None { reason: Some("command_not_found".into()) };
    };
    let Some(flow) = engine.flow_for_command_in_scope(scope, &spec.name) else {
        return MenuPreviewOutcome::None { reason: Some("flow_not_found".into()) };
    };
    let step = match step_id.filter(|s| !s.trim().is_empty()) {
        Some(id) => flow.steps.iter().find(|s| s.id() == id),
        None => flow.steps.first(),
    };
    let Some(step) = step else {
        return MenuPreviewOutcome::None { reason: Some("step_not_found".into()) };
    };
    let copy = engine.copy_for_in_scope(scope, &spec.name).and_then(|c| c.steps.get(step.id()));
    let base = copy
        .map(|c| {
            if c.prompt.trim().is_empty() { c.title.clone() } else { c.prompt.clone() }
        })
        .unwrap_or_default();
    // 手机预览也要显示编排改过的覆盖（2026-12-31 补；之前只看代码默认）。
    let overrides = match req.menu_id {
        Some(id) if id > 0 => ctx
            .engine
            .storage
            .list_copy_overrides(id)
            .await
            .unwrap_or_default(),
        _ => Vec::new(),
    };
    let ov = overrides.as_slice();
    let mut rows: Vec<Vec<MenuPreviewButton>> = Vec::new();
    match step {
        // Show：骨架按钮（命令 / 外链）。
        sousou_core::flow::FlowStep::Show(show) => {
            for b in &show.buttons {
                rows.push(vec![MenuPreviewButton {
                    text: ctx.brand.expand(crate::handlers::flow_overrides::button_label(ov, &b.id, &b.label)),
                    kind: "callback".into(),
                    url: match &b.binding {
                        sousou_core::flow::ButtonBinding::Url { url } => Some(url.clone()),
                        _ => None,
                    },
                    callback: match &b.binding {
                        sousou_core::flow::ButtonBinding::Command { command } => Some(format!("c:{command}")),
                        _ => None,
                    },
                }]);
            }
        }
        // Choose：每个选项一个按钮（回调 `o:<option_id>`，运行时见 `handle_choice_callback`）。
        sousou_core::flow::FlowStep::Choose(choose) => {
            for o in &choose.options {
                rows.push(vec![MenuPreviewButton {
                    text: ctx.brand.expand(crate::handlers::flow_overrides::button_label(ov, &o.id, &o.label)),
                    kind: "callback".into(),
                    url: None,
                    callback: Some(format!("o:{}", o.id)),
                }]);
            }
        }
        _ => {}
    }
    let text = ctx
        .brand
        .expand(crate::handlers::flow_overrides::step_text(ov, step.id(), &base));
    let page = MenuPreviewPage { text, rows };
    MenuPreviewOutcome::Page { page }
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
            return Some(MenuPreviewPage { text: String::new(), rows: Vec::new() });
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
