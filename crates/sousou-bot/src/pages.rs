//! Builtin 页面渲染器：只负责把能力数据渲染成页面内容。
//! 暂时沿用 `(text, keyboard)` 旧签名，后续由 `PageView` 契约逐步替换；
//! Telegram / MiniApp / 后台编排三个适配器共享同一批能力数据。

use crate::handlers::{html_escape, truncate_chars, BotRuntimeContext, TgBot};
use crate::page_view::{ButtonSpec, PageView};
use crate::render::{escape_html, format_count, query_token};
use chrono::Utc;
use sousou_core::*;
use teloxide::prelude::*;
use teloxide::sugar::request::RequestLinkPreviewExt;
use teloxide::types::{ChatId, ChatMemberKind, InlineKeyboardMarkup, ParseMode, Recipient, UserId};
use url::Url;
/// 内置页面清单（唯一来源）：后台编排/校验与渲染共用，禁止在前端另维护一份。
#[derive(Debug, Clone, Copy)]
pub struct BuiltinPageSpec {
    pub key: &'static str,
    pub title: &'static str,
    pub group: &'static str,
    pub description: &'static str,
    pub admin_route: Option<&'static str>,
}

pub const BUILTIN_PAGES: &[BuiltinPageSpec] = &[
    BuiltinPageSpec { key: "me_overview", title: "我的 · 首页", group: "我的", description: "用户中心概览（余额/群频道/建议）", admin_route: None },
    BuiltinPageSpec { key: "me_marketing", title: "我的 · 营销中心", group: "我的", description: "广告类型入口与搜索活跃数据", admin_route: Some("#ad-slots") },
    BuiltinPageSpec { key: "me_bills", title: "我的 · 历史账单", group: "我的", description: "用户最近充值订单", admin_route: Some("#payments") },
    BuiltinPageSpec { key: "me_recharge", title: "我的 · 充值方式", group: "我的", description: "充值方式选择页（USDT/Okpay 由子节点提供）", admin_route: Some("#payment-channels") },
    BuiltinPageSpec { key: "me_usdt", title: "我的 · USDT 充值", group: "我的", description: "USDT-TRC20 金额选择与下单入口", admin_route: Some("#payment-channels") },
    BuiltinPageSpec { key: "me_invite", title: "我的 · 邀请好友", group: "我的", description: "邀请链接、分享按钮与奖励说明", admin_route: None },
    BuiltinPageSpec { key: "me_growth", title: "我的 · 增长台", group: "增长", description: "经营总览/诊断/唯一下一步", admin_route: None },
    BuiltinPageSpec { key: "me_report", title: "增长 · 增长报表", group: "增长", description: "群频道资产、累计数据与趋势", admin_route: None },
    BuiltinPageSpec { key: "me_recall", title: "增长 · 召回提醒", group: "增长", description: "待召回对象与优先处理项", admin_route: None },
    BuiltinPageSpec { key: "me_assets_group", title: "群组管理", group: "资产", description: "我的群组列表 + 添加新群组 + 群设置入口", admin_route: Some("#collection") },
    BuiltinPageSpec { key: "me_assets_channel", title: "频道管理", group: "资产", description: "我的频道列表 + 添加新频道 + 频道设置入口", admin_route: Some("#collection") },
    BuiltinPageSpec { key: "me_clone_bot", title: "首页 · 克隆机器人", group: "首页", description: "通过 @BotFather Token 创建用户克隆 BOT（对话内授权）", admin_route: Some("#sub-bots") },
    BuiltinPageSpec { key: "help", title: "帮助 · 首页", group: "帮助", description: "使用帮助入口总览", admin_route: None },
    BuiltinPageSpec { key: "help_search", title: "帮助 · 搜索教程", group: "帮助", description: "搜索用法说明 + 示例搜索按钮", admin_route: None },
    BuiltinPageSpec { key: "help_index", title: "帮助 · 收录教程", group: "帮助", description: "群组/频道收录步骤说明", admin_route: Some("#submission-queue") },
    BuiltinPageSpec { key: "help_admin", title: "帮助 · 群主管理", group: "帮助", description: "群管能力与管理员命令说明", admin_route: None },
    BuiltinPageSpec { key: "help_growth", title: "帮助 · 增长曝光", group: "帮助", description: "增长工具与曝光说明", admin_route: None },
    BuiltinPageSpec { key: "help_commands", title: "帮助 · 常用命令", group: "帮助", description: "SOSO 命令全集（私聊/群成员/群管理）", admin_route: None },
    BuiltinPageSpec { key: "help_announce", title: "帮助 · 官方公告", group: "帮助", description: "官方频道与搜索公告", admin_route: None },
    BuiltinPageSpec { key: "earn", title: "赚钱 · 首页", group: "赚钱", description: "奖励总览与邀请链接", admin_route: None },
    BuiltinPageSpec { key: "earn_share", title: "赚钱 · 一键分享", group: "赚钱", description: "一键分享邀请链接", admin_route: None },
    BuiltinPageSpec { key: "earn_invite", title: "赚钱 · 邀请好友", group: "赚钱", description: "与「我的 · 邀请好友」共用同一页面", admin_route: None },
    BuiltinPageSpec { key: "earn_badge", title: "赚钱 · 昵称奖励", group: "赚钱", description: "昵称推广奖励领取", admin_route: None },
    BuiltinPageSpec { key: "earn_bio", title: "赚钱 · 个人简介奖励", group: "赚钱", description: "简介推广奖励领取", admin_route: None },
    BuiltinPageSpec { key: "earn_follow", title: "赚钱 · 关注官方频道", group: "赚钱", description: "关注官方频道奖励领取", admin_route: None },
];

pub fn builtin_page_spec(key: &str) -> Option<&'static BuiltinPageSpec> {
    BUILTIN_PAGES.iter().find(|p| p.key == key)
}

fn view(text: String, rows: Vec<Vec<ButtonSpec>>) -> PageView {
    PageView { title: String::new(), body: text, rows, capability: None, body_template: None }
}

/// 模板驱动页面：正文由 `body_vars::default_template(key)` + 动态变量渲染，
/// 同时把模板元数据挂到 PageView，Telegram / MiniApp / 后台编排共用同一份结果。
fn tpl_view(
    ctx: &BotRuntimeContext,
    key: &'static str,
    vars: &[(&'static str, String)],
    rows: Vec<Vec<ButtonSpec>>,
) -> PageView {
    let mut map: std::collections::BTreeMap<&'static str, String> = std::collections::BTreeMap::new();
    for (k, v) in vars {
        map.insert(*k, v.clone());
    }
    let tpl = crate::body_vars::default_template(key).unwrap_or_default().to_string();
    let body = crate::body_vars::resolve_template(&tpl, &ctx.brand, &map);
    let mut pv = view(body, rows);
    pv.body_template = Some(crate::page_view::BodyTemplateMeta {
        key,
        default_template: tpl.clone(),
        template: tpl,
        vars: map,
    });
    pv
}

/// 无 ctx 参数的静态模板页（仅配置变量，不含运行期数据）。
fn static_tpl_view(key: &'static str, rows: Vec<Vec<ButtonSpec>>) -> PageView {
    let brand = crate::brand::current();
    let map = std::collections::BTreeMap::new();
    let tpl = crate::body_vars::default_template(key).unwrap_or_default().to_string();
    let body = crate::body_vars::resolve_template(&tpl, &brand, &map);
    let mut pv = view(body, rows);
    pv.body_template = Some(crate::page_view::BodyTemplateMeta {
        key,
        default_template: tpl.clone(),
        template: tpl,
        vars: map,
    });
    pv
}
/// 🧭 发现更多及关键词（Bot「发现」页；MiniApp 发现页不受影响）。
/// 分类区读取已启用分类及其实际命中关键词（按时间窗搜索次数降序）。
pub(crate) async fn discover_hot_categories(
    ctx: &BotRuntimeContext,
) -> (Vec<sousou_core::discover::CategoryCluster>, Vec<(String, i64)>) {
    let data = crate::queries::discover_categories(&ctx.engine, HotWindow::ThreeDays, 6).await;
    (data.categories, data.unmatched)
}

/// 顶部智能推荐位：统一项模型 → HTML 行内可点击链接（复用 /start q_<token> 搜索）。
/// 搜索深链：唯一通过 TrafficLinkBuilder 签发 search_intent token（未绑定用户，点开 /start 后取真实身份）。
/// 预览模式不写库，仅给一个不可解析的占位；失败时不回退到旧 `q_` 格式。
async fn search_intent_link(ctx: &BotRuntimeContext, keyword: &str, placement: &str) -> Option<String> {
    let keyword = keyword.trim();
    if keyword.is_empty() {
        return None;
    }
    if ctx.preview {
        return Some(format!(
            "https://t.me/{}?start=preview_search_{}",
            ctx.endpoint.username,
            query_token(keyword)
        ));
    }
    let actor = ActorContext::new(
        None,
        IdentitySource::BotApi,
        ctx.bot_id,
        ctx.endpoint.username.clone(),
        None,
        ChatKind::Private,
        EntryKind::DeepLink,
        String::new(),
    );
    let builder = crate::render_frame::live_link_builder(ctx);
    builder
        .search_deep_link(&actor, &TrafficRef::default(), keyword, EntryKind::DeepLink, placement)
        .await
        .ok()
        .flatten()
}

async fn render_discover_recommendations(
    ctx: &BotRuntimeContext,
    uid: i64,
    round: usize,
) -> (String, Vec<crate::discover_more::DiscoverRecommendation>) {
    let (items, report) = crate::discover_more::recommendations_round(ctx, uid, round).await;
    if let Some(reason) = report.degradation.reason.as_deref() {
        tracing::warn!(
            target: "discovery",
            surface = report.surface.as_str(),
            reason,
            "discovery recommendations degraded"
        );
    }
    if items.is_empty() {
        return (
            "✨ <b>为你推荐</b>\n暂无推荐，发送关键词开始探索。".to_string(),
            items,
        );
    }
    let mut lines = vec!["✨ <b>为你推荐</b>".to_string()];
    for (idx, item) in items.iter().enumerate() {
        let crate::discover_more::DiscoverAction::SearchKeyword(keyword) = &item.action;
        let Some(url) = search_intent_link(ctx, keyword, "discovery_top").await else {
            continue;
        };
        let mut line = format!(
            "{}. {} <a href=\"{}\">{}</a>",
            idx + 1,
            item.icon,
            escape_html(&url),
            html_escape(&item.title)
        );
        if let Some(subtitle) = &item.subtitle {
            line.push_str(&format!(" · {}", html_escape(subtitle)));
        }
        lines.push(line);
    }
    (lines.join("\n"), items)
}

/// 反馈按钮用的短标题：最多保留 `max_chars` 个字符，超出用省略号。
fn short_label(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        text.to_string()
    } else {
        format!("{}…", chars[..max_chars].iter().collect::<String>())
    }
}

/// 🧭 发现更多（Bot 菜单「发现」页）：顶部智能推荐位 + 中部内容分类网格 + Bot 专属换一批。
/// 分类顺序由后台分类管理决定；未命中任何分类的搜索词进入「新热词」桶。
pub(crate) async fn render_discover_categories(
    ctx: &BotRuntimeContext,
    uid: i64,
    round: usize,
) -> PageView {
    let (categories, _unmatched) = discover_hot_categories(ctx).await;
    let hint = if categories.is_empty() {
        "暂无分类，请在后台「热搜管理 → 内容分类」创建。".to_string()
    } else {
        String::new()
    };
    let (recommendation, items) = render_discover_recommendations(ctx, uid, round).await;
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    // 「换一批」固定在分类按钮之前，作为键盘第一行；只刷新顶部推荐位。
    rows.push(vec![ButtonSpec::callback(
        "🔄 换一批",
        format!("a:discover.categories:r:{}", round.wrapping_add(1)),
    )]);
    // 推荐反馈：对实体推荐表达「不感兴趣」（写统一 traffic_events，之后发现页不再推荐该主体）。
    let mut seen_peers: std::collections::HashSet<i64> = std::collections::HashSet::new();
    let mut feedback_row: Vec<ButtonSpec> = Vec::new();
    for item in &items {
        let Some(peer_id) = item.peer_id else { continue };
        if !seen_peers.insert(peer_id) {
            continue;
        }
        feedback_row.push(ButtonSpec::callback(
            format!("👎 {}", short_label(&item.title, 10)),
            format!("a:discover.feedback:{round}:{peer_id}"),
        ));
        if feedback_row.len() == 2 {
            rows.push(std::mem::take(&mut feedback_row));
        }
    }
    if !feedback_row.is_empty() {
        rows.push(feedback_row);
    }
    let mut row: Vec<ButtonSpec> = Vec::new();
    for (idx, c) in categories.iter().enumerate() {
        row.push(ButtonSpec::callback(
            format!("{} {}", c.emoji, c.name),
            format!("a:discover.categories:{idx}"),
        ));
        if row.len() == 3 {
            rows.push(std::mem::take(&mut row));
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows.push(vec![ButtonSpec::callback("🔙 返回", "a:nav.start")]);
    tpl_view(
        ctx,
        "category_list",
        &[("推荐位", recommendation), ("分类提示", hint)],
        rows,
    )
    .with_capability("discover.categories")
}

/// 🧭 分类命中关键词（menu|discover|<idx> / menu|discover|new）：
/// 只列出实际命中该分类内容的搜索关键词，按搜索次数降序；点关键词才真正执行搜索。
pub(crate) async fn render_discover_keywords(
    ctx: &BotRuntimeContext,
    uid: i64,
    sel: Option<usize>,
) -> PageView {
    let (categories, unmatched) = discover_hot_categories(ctx).await;
    let mut words: Vec<String> = Vec::new();
    let text = match sel {
        None => {
            for (k, _) in &unmatched {
                words.push(k.clone());
            }
            "🔥 新热词\n\n尚未归入分类的搜索词：\n\n点击关键词即可搜索：".to_string()
        }
        Some(i) => {
            let Some(c) = categories.get(i) else {
                return render_discover_categories(ctx, uid, 0).await;
            };
            for (k, _) in &c.keywords {
                words.push(k.clone());
            }
            if words.is_empty() {
                format!(
                    "🧭 {} {}\n\n该分类暂无命中关键词。\n\n只有用户搜索并命中该分类内容后，关键词才会出现在这里。",
                    c.emoji, c.name
                )
            } else {
                format!(
                    "🧭 {} {}\n\n按触发次数排序的命中关键词：\n\n点击关键词即可搜索：",
                    c.emoji, c.name
                )
            }
        }
    };
    words.truncate(12);
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    let mut row: Vec<ButtonSpec> = Vec::new();
    for kw in words {
        if let Some(url) = search_intent_link(ctx, &kw, "discover_category").await {
            row.push(ButtonSpec::url(kw, url));
            if row.len() == 3 {
                rows.push(std::mem::take(&mut row));
            }
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows.push(vec![ButtonSpec::callback("🔙 返回", "a:discover.categories")]);
    view(text, rows).with_capability("discover.categories")
}

// ============================================================================
// 排行榜（Bot）：总览 + 单榜详情（与 MiniApp / 后台共用 ranking_snapshots）
// ============================================================================

pub(crate) fn rank_board_icon(key: &str) -> &'static str {
    match key {
        "newcomer" => "⭐",
        "channel" => "📣",
        "group" => "👥",
        "video" => "🎉",
        _ => "🏆",
    }
}

/// 固定四榜顺序：新秀 → 频道 → 群组 → 内容；旧版遗留 def（若数据库尚未清）一律不展示。
pub fn ordered_ranking_defs(defs: &[RankingDef]) -> Vec<RankingDef> {
    const ORDER: [&str; 4] = ["newcomer", "channel", "group", "video"];
    ORDER
        .iter()
        .filter_map(|key| defs.iter().find(|d| d.enabled && d.key == *key).cloned())
        .collect()
}

/// 四榜 tab 固定键与兜底标题（同一行展示；缺 def 时仍可见）。
const RANK_TAB_KEYS: [(&str, &str); 4] = [
    ("newcomer", "新秀榜"),
    ("channel", "频道榜"),
    ("group", "群组榜"),
    ("video", "内容榜"),
];

/// 内容榜子榜固定键：视频 / 图片 / 音乐 / 消息 / 文件（仅 board=video 时展示）。
const RANK_CONTENT_SUBS: [(&str, &str, &str); 5] = [
    ("video", "🎬", "视频"),
    ("photo", "🖼️", "图片"),
    ("music", "🎧", "音乐"),
    ("message", "💬", "消息"),
    ("file", "📁", "文件"),
];

const RANK_PAGE_SIZE: usize = 10;

/// Bot 榜单页统一状态：`a:ranking.board:<board>:<sub>:<sort>:<minor>:<page>`。
#[derive(Debug, Clone)]
pub(crate) struct RankPageState {
    pub board: String,
    /// 仅 `board=video` 有效：all / video / photo / music / message / file。
    pub sub: String,
    /// rel（综合，默认）| new（最新）。
    pub sort: String,
    /// 过滤成人内容（与搜索页 minor 过滤同一语义）。
    pub minor: bool,
    pub page: usize,
}

impl Default for RankPageState {
    fn default() -> Self {
        Self {
            board: "newcomer".to_string(),
            sub: "all".to_string(),
            sort: "rel".to_string(),
            minor: false,
            page: 1,
        }
    }
}

impl RankPageState {
    /// 兼容旧回调：允许只传 board（如 `newcomer`），缺省字段取默认值。
    pub(crate) fn parse(raw: &str) -> Self {
        let mut st = Self::default();
        let parts: Vec<&str> = raw.split(':').collect();
        let get = |i: usize| parts.get(i).copied().unwrap_or("").trim();
        if RANK_TAB_KEYS.iter().any(|(k, _)| *k == get(0)) {
            st.board = get(0).to_string();
        }
        let sub = get(1);
        if sub == "all" || RANK_CONTENT_SUBS.iter().any(|(k, _, _)| *k == sub) {
            st.sub = sub.to_string();
        }
        if st.board != "video" {
            st.sub = "all".to_string();
        }
        if get(2) == "new" {
            st.sort = "new".to_string();
        }
        st.minor = get(3) == "1";
        if let Ok(page) = get(4).parse::<usize>() {
            st.page = page.max(1);
        }
        st
    }

    fn with_board(&self, board: &str) -> Self {
        Self {
            board: board.to_string(),
            sub: "all".to_string(),
            sort: self.sort.clone(),
            minor: self.minor,
            page: 1,
        }
    }

    fn with_sub(&self, sub: &str) -> Self {
        Self {
            sub: sub.to_string(),
            page: 1,
            ..self.clone()
        }
    }

    fn with_sort(&self, sort: &str) -> Self {
        Self {
            sort: sort.to_string(),
            page: 1,
            ..self.clone()
        }
    }

    fn with_minor(&self, minor: bool) -> Self {
        Self {
            minor,
            page: 1,
            ..self.clone()
        }
    }

    fn with_page(&self, page: usize) -> Self {
        Self {
            page,
            ..self.clone()
        }
    }

    fn callback(&self) -> String {
        format!(
            "a:ranking.board:{}:{}:{}:{}:{}",
            self.board,
            self.sub,
            self.sort,
            if self.minor { 1 } else { 0 },
            self.page
        )
    }
}

pub(crate) fn rank_item_title(it: &serde_json::Value) -> String {
    it.get("title")
        .and_then(|v| v.as_str())
        .or_else(|| it.get("username").and_then(|v| v.as_str()))
        .unwrap_or("")
        .trim()
        .to_string()
}

pub(crate) fn rank_item_sub(it: &serde_json::Value, def_key: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    if def_key == "video" {
        if let Some(t) = it
            .get("source_peer_title")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push(format!("来源 {}", t));
        } else if let Some(u) = it
            .get("source_peer_username")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            parts.push(format!("来源 @{}", u.trim_start_matches('@')));
        }
        let views = it
            .get("views")
            .and_then(|v| v.as_i64())
            .or_else(|| it.get("avg_views").and_then(|v| v.as_i64()))
            .unwrap_or(0);
        if views > 0 {
            parts.push(format!("{} 次观看", views));
        }
        return parts.join(" · ");
    }
    if let Some(u) = it
        .get("username")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("@{}", u.trim_start_matches('@')));
    }
    let members = it.get("member_count").and_then(|v| v.as_i64()).unwrap_or(0);
    if members > 0 {
        parts.push(format!("{} 人", members));
    }
    if let Some(g) = it
        .get("grade")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && *s != "-")
    {
        parts.push(format!("评级 {}", g));
    }
    parts.join(" · ")
}

pub(crate) fn short_button_label(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

fn rank_tab_title(defs: &[RankingDef], key: &str, fallback: &str) -> String {
    ordered_ranking_defs(defs)
        .into_iter()
        .find(|d| d.key == key)
        .map(|d| d.title.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

fn rank_heading(defs: &[RankingDef], board: &str, sub: &str) -> String {
    if board == "video" {
        let fallback = match sub {
            "video" => "🎬 视频榜",
            "photo" => "🖼️ 图片榜",
            "music" => "🎧 音乐榜",
            "message" => "💬 消息榜",
            "file" => "📁 文件榜",
            _ => "🎉 内容总榜",
        };
        return fallback.to_string();
    }
    let fallback = RANK_TAB_KEYS
        .iter()
        .find(|(k, _)| *k == board)
        .map(|(_, t)| *t)
        .unwrap_or("榜单");
    format!("{} {}", rank_board_icon(board), rank_tab_title(defs, board, fallback))
}

fn rank_item_timestamp(it: &serde_json::Value, board: &str) -> i64 {
    let keys: &[&str] = match board {
        "video" => &["published_at"],
        "newcomer" => &["first_indexed_at", "activity_at"],
        _ => &["activity_at", "first_indexed_at", "published_at"],
    };
    for key in keys {
        if let Some(ts) = it
            .get(*key)
            .and_then(|v| v.as_str())
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|dt| dt.timestamp())
        {
            return ts;
        }
    }
    0
}

/// 榜单页唯一渲染入口（四榜 tab + 内容子榜 + 最新/过滤/下一页/返回首页）。
async fn render_rank_page(ctx: &BotRuntimeContext, state: &RankPageState, template_key: &'static str) -> PageView {
    let defs = ctx.engine.storage.list_ranking_defs().await.unwrap_or_default();
    let mut items: Vec<serde_json::Value> = if state.board == "video" {
        build_content_boards(ctx.engine.storage.as_ref())
            .await
            .get(&state.sub)
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    } else {
        ctx.engine
            .storage
            .get_ranking_snapshot(&state.board)
            .await
            .ok()
            .flatten()
            .and_then(|s| s.items.as_array().cloned())
            .unwrap_or_default()
    };

    if state.minor {
        items.retain(|it| !it.get("is_nsfw").and_then(|v| v.as_bool()).unwrap_or(false));
    }
    if state.sort == "new" {
        if state.board == "video" {
            sort_content_items(&mut items, "new");
        } else {
            items.sort_by(|a, b| {
                rank_item_timestamp(b, &state.board).cmp(&rank_item_timestamp(a, &state.board))
            });
        }
    }

    let total = items.len();
    let total_pages = total.div_ceil(RANK_PAGE_SIZE).max(1);
    let page = state.page.clamp(1, total_pages);
    let start = (page - 1) * RANK_PAGE_SIZE;
    let has_next = page < total_pages;

    let entries_text = if total == 0 {
        "暂无达标榜单数据".to_string()
    } else {
        let mut lines: Vec<String> = Vec::new();
        if total_pages > 1 {
            lines.push(format!("<i>第 {}/{} 页</i>", page, total_pages));
        }
        for (offset, it) in items.iter().skip(start).take(RANK_PAGE_SIZE).enumerate() {
            let rank_no = start + offset + 1;
            let title = rank_item_title(it);
            let title_disp = if title.is_empty() {
                format!("条目 {}", rank_no)
            } else {
                title
            };
            let sub = rank_item_sub(it, if state.board == "video" { "video" } else { &state.board });
            let mut line = format!("{}. <b>{}</b>", rank_no, escape_html(&title_disp));
            if !sub.is_empty() {
                line.push_str(&format!("\n   <i>{}</i>", escape_html(&sub)));
            }
            lines.push(line);
        }
        lines.join("\n")
    };

    let heading = rank_heading(&defs, &state.board, &state.sub);
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();

    // 内容子榜行（仅 board=video）：向上展开，位于四榜 tab 行上方。
    if state.board == "video" {
        rows.push(
            RANK_CONTENT_SUBS
                .iter()
                .map(|(code, icon, label)| {
                    let on = state.sub == *code;
                    ButtonSpec::callback(
                        format!("{}{} {}", if on { "✓" } else { "" }, icon, label),
                        state.with_sub(code).callback(),
                    )
                })
                .collect(),
        );
    }

    // 四榜 tab 行（默认新秀榜）；内容子榜行向上展开，排在它的上方。
    rows.push(
        RANK_TAB_KEYS
            .iter()
            .map(|(key, fallback)| {
                let on = state.board == *key;
                let title = rank_tab_title(&defs, key, fallback);
                ButtonSpec::callback(
                    format!("{}{} {}", if on { "✓" } else { "" }, rank_board_icon(key), title),
                    state.with_board(key).callback(),
                )
            })
            .collect(),
    );

    // 控制行：最新/综合（两态互斥，默认综合但显示“最新”）· 过滤 · 下一页(有条件) · 返回首页。
    let mut controls: Vec<ButtonSpec> = Vec::new();
    let (next_sort, sort_label) = if state.sort == "new" {
        ("rel", "♻️ 综合")
    } else {
        ("new", "🆕 最新")
    };
    controls.push(ButtonSpec::callback(
        sort_label,
        state.with_sort(next_sort).callback(),
    ));
    let (next_minor, minor_label) = if state.minor {
        (false, "🔄 过滤")
    } else {
        (true, "🔞 过滤")
    };
    controls.push(ButtonSpec::callback(
        minor_label,
        state.with_minor(next_minor).callback(),
    ));
    if has_next {
        controls.push(ButtonSpec::callback(
            "下一页",
            state.with_page(page + 1).callback(),
        ));
    }
    controls.push(ButtonSpec::callback("🏠 返回首页", "a:nav.start"));
    rows.push(controls);

    if template_key == "ranking_board" {
        tpl_view(
            ctx,
            "ranking_board",
            &[
                ("榜单标题", escape_html(&heading)),
                ("榜单条目", entries_text),
            ],
            rows,
        )
        .with_capability("ranking.board")
    } else {
        let overview = format!("<b>{}</b>\n\n{}", escape_html(&heading), entries_text);
        tpl_view(ctx, "ranking_index", &[("榜单总览", overview)], rows)
            .with_capability("ranking.overview")
    }
}

pub(crate) async fn render_rank_overview(ctx: &BotRuntimeContext) -> PageView {
    render_rank_page(ctx, &RankPageState::default(), "ranking_index").await
}

/// `raw` 可为旧式单个 board key（newcomer|channel|group|video），
/// 或完整状态串 `board:sub:sort:minor:page`（后台编排实时切换用）。
pub(crate) async fn render_rank_board(ctx: &BotRuntimeContext, raw: &str) -> PageView {
    render_rank_page(ctx, &RankPageState::parse(raw), "ranking_board").await
}
// ============================================================================
// 我的 / 营销中心 / 充值 / 邀请 / 增长台 / 增长报表 / 召回提醒
// ============================================================================

pub(crate) fn me_cb(label: impl Into<String>, data: impl Into<String>) -> ButtonSpec {
    ButtonSpec::callback(label.into(), data.into())
}

pub(crate) fn me_url(label: impl Into<String>, raw: &str) -> ButtonSpec {
    match Url::parse(raw) {
        Ok(u) => ButtonSpec::url(label.into(), u.to_string()),
        Err(_) => ButtonSpec::callback(label.into(), "a:nav.soon:链接"),
    }
}

pub(crate) fn pct_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

pub(crate) fn fmt_usdt4(cents: i64) -> String {
    format!("{:.4}", cents as f64 / 100.0)
}

pub(crate) fn fmt_usdt2(cents: i64) -> String {
    format!("{:.2}", cents as f64 / 100.0)
}

pub(crate) fn tg_display_name(u: &teloxide::types::User) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if !u.first_name.trim().is_empty() {
        parts.push(u.first_name.as_str());
    }
    if let Some(last) = u.last_name.as_deref() {
        if !last.trim().is_empty() {
            parts.push(last);
        }
    }
    let full = parts.join(" ");
    if !full.is_empty() {
        full
    } else if let Some(un) = &u.username {
        format!("@{}", un)
    } else {
        format!("用户 {}", u.id.0)
    }
}

pub(crate) struct MeAssets {
    wallet: WalletAccount,
    pub(crate) owned: Vec<GroupSettings>,
    groups: Vec<GroupSettings>,
    channels: Vec<GroupSettings>,
}

pub(crate) async fn me_assets(ctx: &BotRuntimeContext, uid: i64) -> MeAssets {
    let wallet = ctx.engine.storage.get_wallet(uid).await.unwrap_or_default();
    let owned = ctx
        .engine
        .storage
        .list_group_settings_by_owner(uid)
        .await
        .unwrap_or_default();
    let channels: Vec<GroupSettings> = owned
        .iter()
        .filter(|g| g.chat_type.eq_ignore_ascii_case("channel"))
        .cloned()
        .collect();
    let groups: Vec<GroupSettings> = owned
        .iter()
        .filter(|g| !g.chat_type.eq_ignore_ascii_case("channel"))
        .cloned()
        .collect();
    MeAssets { wallet, owned, groups, channels }
}

pub(crate) async fn show_callback_page(
    bot: &TgBot,
    q: &teloxide::types::CallbackQuery,
    text: &str,
    kb: InlineKeyboardMarkup,
) {
    if let Some(message) = q.regular_message() {
        let _ = bot
            .edit_message_text(message.chat.id, message.id, text.to_string())
            .parse_mode(ParseMode::Html)
            .disable_link_preview(true)
            .reply_markup(kb)
            .await;
    }
}

pub(crate) async fn weekly_report_enabled(ctx: &BotRuntimeContext, uid: i64) -> bool {
    let key = format!("weekly_report:{}", uid);
    ctx.engine
        .storage
        .get_setting(&key)
        .await
        .ok()
        .flatten()
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

pub(crate) async fn render_me_overview(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
) -> PageView {
    let a = me_assets(ctx, uid).await;
    let first = a.owned.first().map(|g| g.chat_title.clone()).unwrap_or_default();
    let auto = a.groups.len();
    let assist = a.channels.len();
    let suggestion = if first.is_empty() {
        "添加群组或频道后生成增长建议".to_string()
    } else {
        format!("为「{}」开启自荐", html_escape(&first))
    };
    tpl_view(
        ctx,
        "me_overview",
        &[
            ("用户ID", uid.to_string()),
            ("用户昵称", html_escape(display_name)),
            ("营销余额", fmt_usdt4(a.wallet.ad_balance_cents)),
            ("联盟余额", fmt_usdt4(a.wallet.earning_balance_cents)),
            ("群组数", a.groups.len().to_string()),
            ("频道数", a.channels.len().to_string()),
            ("待办自荐", auto.to_string()),
            ("待办助力", assist.to_string()),
            ("增长建议", suggestion),
        ],
        Vec::new(),
    )
    .with_capability("me.overview")
}

pub(crate) async fn render_me_marketing(ctx: &BotRuntimeContext, uid: i64) -> PageView {
    let a = me_assets(ctx, uid).await;
    let analytics = ctx.engine.storage.query_analytics(30, 5).await.ok();
    let stats = if let Some(an) = analytics {
        let mut lines = vec![
            format!("• 总搜索：{}", an.total_queries),
            format!("• 活跃用户：{}", an.unique_users),
        ];
        for (bot, cnt) in an.by_bot.iter().take(6) {
            lines.push(format!("• @{} 搜索：{}", html_escape(bot), cnt));
        }
        lines.join("\n")
    } else {
        "• 暂无统计数据".to_string()
    };
    tpl_view(
        ctx,
        "me_marketing",
        &[
            ("营销余额", fmt_usdt2(a.wallet.ad_balance_cents)),
            ("平台活跃统计", stats),
        ],
        Vec::new(),
    )
    .with_capability("me.marketing")
}

/// 营销中心 · 统一广告中心（6 类 SOSO 广告位目录 → 广告位列表 → 购买入口）。
pub(crate) async fn render_ads_center(ctx: &BotRuntimeContext, uid: i64, kind: &str) -> PageView {
    let kind = kind.trim();
    if kind == AD_KIND_KEYWORD_RANK {
        return render_keyword_ad_home(ctx).await;
    }
    let wallet = ctx.engine.storage.get_wallet(uid).await.unwrap_or_default();
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    if kind.is_empty() || !ad_kind_valid(kind) {
        let text = format!(
            "📈 <b>{} 营销中心</b>\n\n🪙 营销余额：<code>{}</code> USDT\n\n👇 请选择广告类型：",
            html_escape(&ctx.brand.name),
            fmt_usdt2(wallet.ad_balance_cents)
        );
        for chunk in AD_KIND_OPTIONS.chunks(2) {
            rows.push(
                chunk
                    .iter()
                    .map(|(key, label)| {
                        ButtonSpec::callback((*label).to_string(), format!("a:ads.center:{key}"))
                    })
                    .collect(),
            );
        }
        rows.push(vec![
            ButtonSpec::callback("💳 充值", "a:me.recharge"),
            ButtonSpec::callback("📜 历史账单", "a:me.billing"),
        ]);
        return view(text, rows).with_capability("ads.center");
    }
    let label = ad_kind_label(kind);
    let mut text = format!(
        "📈 <b>{label}</b>\n\n🪙 营销余额：<code>{}</code> USDT\n",
        fmt_usdt2(wallet.ad_balance_cents)
    );
    let slots: Vec<AdSlot> = ctx
        .engine
        .storage
        .list_ad_slots(false)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|s| s.kind == kind)
        .collect();
    if slots.is_empty() {
        text.push_str("\n该类型暂未开放广告位，请稍后在后台启用。\n");
    } else {
        text.push_str("\n👇 选择广告位购买（价格与投放时长由后台配置）：\n");
        for s in &slots {
            let price = if s.price_cents > 0 {
                format!("{} USDT", fmt_usdt2(s.price_cents))
            } else {
                "免费".to_string()
            };
            rows.push(vec![ButtonSpec::callback(
                format!("🛒 {} · {} / {} 天", s.name, price, s.duration_days),
                format!("a:ads.center:buy:{}", s.id),
            )]);
        }
    }
    let orders = ctx
        .engine
        .storage
        .list_ad_orders(None, Some(uid), 5)
        .await
        .unwrap_or_default();
    if !orders.is_empty() {
        text.push_str("\n🧾 <b>我的最近广告订单</b>\n");
        for o in orders {
            text.push_str(&format!(
                "• #{} {} · {} · {} USDT\n",
                o.id,
                html_escape(&o.title),
                ad_order_status_label(&o.status),
                fmt_usdt2(o.price_cents)
            ));
        }
    }
    rows.push(vec![
        ButtonSpec::callback("🔄 刷新", format!("a:ads.center:{kind}")),
        ButtonSpec::callback("↩️ 返回", "a:ads.center"),
    ]);
    view(text, rows).with_capability("ads.center")
}

fn rank_emoji(rank: i32) -> &'static str {
    const EMOJI: [&str; 11] = ["", "1️⃣", "2️⃣", "3️⃣", "4️⃣", "5️⃣", "6️⃣", "7️⃣", "8️⃣", "9️⃣", "🔟"];
    EMOJI.get(rank.max(0) as usize).copied().unwrap_or("•")
}

fn keyword_rank_unit(days: i32) -> String {
    if days == 30 {
        "月".to_string()
    } else {
        format!("{days}天")
    }
}

fn beijing_time(dt: chrono::DateTime<Utc>) -> String {
    let offset = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
    dt.with_timezone(&offset).format("%Y-%m-%d %H:%M:%S").to_string()
}

async fn store_keyword_token(ctx: &BotRuntimeContext, keyword: &str) -> Option<String> {
    let token = query_token(keyword);
    ctx.engine
        .storage
        .put_query_token(&token, keyword)
        .await
        .ok()
        .map(|_| token)
}

fn keyword_rank_unavailable(ctx: &BotRuntimeContext, message: &str) -> PageView {
    let _ = ctx;
    view(
        message.to_string(),
        vec![vec![ButtonSpec::callback("🔙 返回", "a:ads.center")]],
    )
    .with_capability("ads.keyword_price")
}

/// 关键词排名广告首页：/key 入口、热门关键词、7天内到期。
pub(crate) async fn render_keyword_ad_home(ctx: &BotRuntimeContext) -> PageView {
    let _ = ctx;
    let text = "🔑 <b>关键词排名广告</b>\n\n发送 <code>/key 关键词</code> 查询命中分类、实际搜索次数与 1–10 名次报价。\n\n点击下方按钮查看热门关键词或 7 天内到期的名次。".to_string();
    let rows = vec![
        vec![
            ButtonSpec::callback("🔥 热门关键词", "a:ads.keyword:hot"),
            ButtonSpec::callback("⏳ 7天内到期", "a:ads.keyword:expiring"),
        ],
        vec![ButtonSpec::callback("🔙 返回", "a:ads.center")],
    ];
    view(text, rows).with_capability("ads.keyword_price")
}

/// `/key 关键词`：名次库存 + 实际搜索次数 + 购买/到期提醒入口。
pub(crate) async fn render_keyword_rank_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    keyword: &str,
) -> PageView {
    let keyword = keyword.trim();
    if keyword.is_empty() {
        return render_keyword_ad_home(ctx).await;
    }
    let Some(slot) = primary_keyword_rank_slot(ctx.engine.storage.as_ref())
        .await
        .ok()
        .flatten()
    else {
        return keyword_rank_unavailable(ctx, "关键词排名广告暂未配置。");
    };
    if !slot.enabled {
        return keyword_rank_unavailable(ctx, "关键词排名广告暂未开放，请稍后再试。");
    }
    let board = match build_keyword_rank_board(
        ctx.engine.storage.as_ref(),
        &slot,
        keyword,
        Some(uid),
        Utc::now(),
    )
    .await
    {
        Ok(b) => b,
        Err(e) => {
            return keyword_rank_unavailable(ctx, &format!("查询失败：{}", html_escape(&e.to_string())));
        }
    };
    let Some(token) = store_keyword_token(ctx, &board.keyword).await else {
        return keyword_rank_unavailable(ctx, "暂时无法生成关键词按钮，请稍后重试。");
    };
    let unit = keyword_rank_unit(board.duration_days);
    let mut text = format!(
        "🔑 关键词：{}\n📂 命中分类：{}\n📈 昨日直接搜索：{}\n🔗 昨日关联展现：{}\n📈 前日直接搜索：{}\n🔗 前日关联展现：{}\n📉 近7日搜索量：{}\n👤 近7日搜索人数：{} 人\n📣 已售名次：{}/{} · 到期提醒订阅：{} 人\n\n",
        html_escape(&board.keyword),
        html_escape(board.category_name.as_deref().unwrap_or("未分类")),
        board.yesterday_searches,
        board.snapshot.related_impressions_yesterday,
        board.day_before_searches,
        board.snapshot.related_impressions_day_before,
        board.seven_day_searches,
        board.snapshot.seven_day_unique_searchers,
        board.occupied_count,
        board.ranks.len(),
        board.reminder_count,
    );
    for entry in &board.ranks {
        let price = fmt_usdt2(entry.price_cents);
        let status = if entry.pending_review {
            "待审核".to_string()
        } else if entry.occupied {
            match entry.expires_at {
                Some(exp) => format!("已售（到期 {}）", beijing_time(exp)),
                None => "已售".to_string(),
            }
        } else {
            "可购买".to_string()
        };
        text.push_str(&format!(
            "{} 第{}名 · {} USDT/{} · {}\n",
            rank_emoji(entry.rank),
            entry.rank,
            price,
            unit,
            status
        ));
    }
    if !board.related.is_empty() {
        text.push_str("\n🔗 同分类热搜词：");
        text.push_str(
            &board
                .related
                .iter()
                .map(|(kw, n)| format!("{} · {}次", html_escape(kw), n))
                .collect::<Vec<_>>()
                .join("、"),
        );
    }

    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    let mut rank_row: Vec<ButtonSpec> = Vec::new();
    for entry in &board.ranks {
        let btn = if !entry.occupied {
            ButtonSpec::callback(
                format!("{} 立即购买", rank_emoji(entry.rank)),
                format!("a:ads.keyword:buy:{token}:{}", entry.rank),
            )
        } else if entry.pending_review {
            ButtonSpec::callback(
                format!("{} 待审核", rank_emoji(entry.rank)),
                format!("a:ads.keyword:busy:{}", entry.rank),
            )
        } else if entry.expires_at.is_some() {
            if entry.reminder_subscribed {
                ButtonSpec::callback(
                    format!("{} 取消提醒", rank_emoji(entry.rank)),
                    format!("a:ads.keyword:unremind:{token}:{}", entry.rank),
                )
            } else {
                ButtonSpec::callback(
                    format!("{} 到期提醒", rank_emoji(entry.rank)),
                    format!("a:ads.keyword:remind:{token}:{}", entry.rank),
                )
            }
        } else {
            ButtonSpec::callback(
                format!("{} 已售", rank_emoji(entry.rank)),
                format!("a:ads.keyword:busy:{}", entry.rank),
            )
        };
        rank_row.push(btn);
        if rank_row.len() == 2 {
            rows.push(std::mem::take(&mut rank_row));
        }
    }
    if !rank_row.is_empty() {
        rows.push(rank_row);
    }
    let mut rel_row: Vec<ButtonSpec> = Vec::new();
    for (kw, n) in &board.related {
        if let Some(rel_token) = store_keyword_token(ctx, kw).await {
            rel_row.push(ButtonSpec::callback(
                format!("{} · {}次", truncate_chars(kw, 14), n),
                format!("a:ads.keyword:view:{rel_token}"),
            ));
            if rel_row.len() == 2 {
                rows.push(std::mem::take(&mut rel_row));
            }
        }
    }
    if !rel_row.is_empty() {
        rows.push(rel_row);
    }
    rows.push(vec![
        ButtonSpec::callback("🔥 热门关键词", "a:ads.keyword:hot"),
        ButtonSpec::callback("⏳ 7天内到期", "a:ads.keyword:expiring"),
    ]);
    rows.push(vec![ButtonSpec::callback("🔙 返回", "a:ads.keyword:home")]);
    view(text, rows).with_capability("ads.keyword_price")
}

/// 立即购买名次后的 24h 锁价确认页（复用统一订单确认页完成支付）。
pub(crate) async fn render_keyword_rank_quote(
    ctx: &BotRuntimeContext,
    uid: i64,
    order_id: i64,
) -> PageView {
    let Some(order) = ctx
        .engine
        .storage
        .get_ad_order(order_id)
        .await
        .ok()
        .flatten()
        .filter(|o| o.owner_tg_uid == uid && o.kind == AD_KIND_KEYWORD_RANK)
    else {
        return view(
            "订单不存在或无权查看。".to_string(),
            vec![vec![ButtonSpec::callback("🔙 返回", "a:ads.center")]],
        )
        .with_capability("ads.keyword_price");
    };
    let Some(token) = store_keyword_token(ctx, &order.keyword).await else {
        return keyword_rank_unavailable(ctx, "暂时无法生成关键词按钮，请稍后重试。");
    };
    let rank = order.rank_position.unwrap_or(0);
    let mut rows = vec![vec![ButtonSpec::callback(
        "↩️ 返回",
        format!("a:ads.keyword:view:{token}"),
    )]];
    if order.status == AD_ORDER_PENDING_PAYMENT {
        let expired = order.quote_expires_at.is_some_and(|until| until <= Utc::now());
        let mut text = format!(
            "关键词：{}\n名次：{}\n\n价格：{} USDT\n\n⏳ 该专属报价24小时内只降不涨，锁价不保留名次。",
            html_escape(&order.keyword),
            rank_emoji(rank),
            fmt_usdt2(order.price_cents),
        );
        if expired {
            text.push_str("\n\n⚠️ 该报价已超过24小时，请返回重新查询价格。");
        } else {
            rows[0].push(ButtonSpec::callback(
                "✅ 确认支付",
                format!("a:ads.center:order:{}", order.id),
            ));
        }
        view(text, rows).with_capability("ads.keyword_price")
    } else {
        let text = format!(
            "关键词：{}\n名次：{}\n价格：{} USDT\n\n当前状态：{}",
            html_escape(&order.keyword),
            rank_emoji(rank),
            fmt_usdt2(order.price_cents),
            html_escape(ad_order_status_label(&order.status)),
        );
        rows.push(vec![ButtonSpec::callback(
            "查看订单",
            format!("a:ads.center:order:{}", order.id),
        )]);
        view(text, rows).with_capability("ads.keyword_price")
    }
}

/// 已售名次的到期提醒订阅/取消结果页。
pub(crate) async fn render_keyword_rank_reminder(
    ctx: &BotRuntimeContext,
    uid: i64,
    keyword: &str,
    rank: i32,
    subscribed: bool,
) -> PageView {
    let keyword = keyword.trim();
    let Some(slot) = primary_keyword_rank_slot(ctx.engine.storage.as_ref())
        .await
        .ok()
        .flatten()
    else {
        return keyword_rank_unavailable(ctx, "关键词排名广告暂未配置。");
    };
    let board = match build_keyword_rank_board(
        ctx.engine.storage.as_ref(),
        &slot,
        keyword,
        Some(uid),
        Utc::now(),
    )
    .await
    {
        Ok(b) => b,
        Err(e) => {
            return keyword_rank_unavailable(ctx, &format!("查询失败：{}", html_escape(&e.to_string())));
        }
    };
    let Some(token) = store_keyword_token(ctx, &board.keyword).await else {
        return keyword_rank_unavailable(ctx, "暂时无法生成关键词按钮，请稍后重试。");
    };
    let Some(entry) = board.ranks.iter().find(|r| r.rank == rank) else {
        return keyword_rank_unavailable(ctx, "名次无效。");
    };
    let expiry = entry
        .expires_at
        .map(beijing_time)
        .unwrap_or_else(|| "待审核".to_string());
    let title = if subscribed {
        "✅ 已订阅广告位到期提醒"
    } else {
        "已取消广告位到期提醒"
    };
    let text = format!(
        "{}\n\n关键词：{} · 第{}名\n今日市场价：{} USDT/{}\n广告位到期时间（北京时间）：{}\n昨日直接搜索：{} 次\n近7日搜索量：{} 次\n\n🔔 该名次到期时会通知您。购买价格以届时报价为准。",
        title,
        html_escape(&board.keyword),
        rank,
        fmt_usdt2(entry.price_cents),
        keyword_rank_unit(board.duration_days),
        expiry,
        board.yesterday_searches,
        board.seven_day_searches,
    );
    let toggle = if subscribed {
        ButtonSpec::callback(
            "取消到期提醒",
            format!("a:ads.keyword:unremind:{token}:{rank}"),
        )
    } else {
        ButtonSpec::callback(
            "订阅到期提醒",
            format!("a:ads.keyword:remind:{token}:{rank}"),
        )
    };
    let rows = vec![
        vec![toggle],
        vec![ButtonSpec::callback(
            "查看全部名次和价格",
            format!("a:ads.keyword:view:{token}"),
        )],
    ];
    view(text, rows).with_capability("ads.keyword_price")
}

/// 热门关键词（按近 7 日实际搜索次数） → 分别打开 `/key 关键词` 页面。
pub(crate) async fn render_keyword_rank_hot(ctx: &BotRuntimeContext) -> PageView {
    let data = crate::queries::hot_keywords(&ctx.engine, HotWindow::SevenDays, 10).await;
    let mut text = "🔥 热门关键词\n\n按近7日搜索次数排序，点击查看名次与报价：".to_string();
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    let mut row: Vec<ButtonSpec> = Vec::new();
    for (idx, r) in data.keywords.iter().enumerate() {
        if let Some(token) = store_keyword_token(ctx, &r.keyword).await {
            row.push(ButtonSpec::callback(
                format!("{}. {} · {}次", idx + 1, truncate_chars(&r.keyword, 14), r.count),
                format!("a:ads.keyword:view:{token}"),
            ));
            if row.len() == 2 {
                rows.push(std::mem::take(&mut row));
            }
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    if data.keywords.is_empty() {
        text.push_str("\n\n暂无搜索记录。");
    }
    rows.push(vec![ButtonSpec::callback("🔙 返回", "a:ads.keyword:home")]);
    view(text, rows).with_capability("ads.keyword_price")
}

/// 7 天内到期的关键词排名名次。
pub(crate) async fn render_keyword_rank_expiring(ctx: &BotRuntimeContext) -> PageView {
    let orders = expiring_keyword_rank_orders(ctx.engine.storage.as_ref(), Utc::now(), 7)
        .await
        .unwrap_or_default();
    let mut text = "⏳ 关键词排名 · 7天内到期\n\n".to_string();
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    if orders.is_empty() {
        text.push_str("暂无 7 天内到期的关键词。");
    } else {
        let mut seen = std::collections::HashSet::new();
        let mut row: Vec<ButtonSpec> = Vec::new();
        for o in &orders {
            let rank = o.rank_position.unwrap_or(0);
            if !seen.insert((o.keyword.to_lowercase(), rank)) {
                continue;
            }
            text.push_str(&format!(
                "• {} · 第{}名 · 到期 {}\n",
                html_escape(&o.keyword),
                rank,
                o.ends_at.map(beijing_time).unwrap_or_else(|| "—".to_string())
            ));
            if rows.len() < 6 {
                if let Some(token) = store_keyword_token(ctx, &o.keyword).await {
                    row.push(ButtonSpec::callback(
                        format!("{} · 第{}名", truncate_chars(&o.keyword, 14), rank),
                        format!("a:ads.keyword:view:{token}"),
                    ));
                    if row.len() == 2 {
                        rows.push(std::mem::take(&mut row));
                    }
                }
            }
        }
        if !row.is_empty() {
            rows.push(row);
        }
    }
    rows.push(vec![
        ButtonSpec::callback("查看全部", "a:ads.keyword:home"),
        ButtonSpec::callback("热门关键词", "a:ads.keyword:hot"),
    ]);
    rows.push(vec![ButtonSpec::callback("🔙 返回", "a:ads.keyword:home")]);
    view(text, rows).with_capability("ads.keyword_price")
}

pub(crate) async fn render_me_bills(ctx: &BotRuntimeContext, uid: i64) -> PageView {
    let orders = ctx
        .engine
        .storage
        .list_payment_orders_for_user(uid, 10)
        .await
        .unwrap_or_default();
    let bills_text = if orders.is_empty() {
        "\n暂无充值订单。".to_string()
    } else {
        let blocks: Vec<String> = orders
            .iter()
            .map(|o| {
                let st = match o.status.as_str() {
                    "paid" => "已支付",
                    "pending" | "created" => "待支付",
                    "expired" => "已过期",
                    "failed" => "失败",
                    other => other,
                };
                format!("\n🧾 <code>{}</code>\n{} · {}", html_escape(&o.order_id), fmt_usdt2(o.amount_cents), st)
            })
            .collect();
        blocks.join("\n")
    };
    tpl_view(ctx, "me_bills", &[("账单列表", bills_text)], Vec::new()).with_capability("me.billing")
}

pub(crate) fn render_me_recharge(_back_cb: &str) -> PageView {
    static_tpl_view("me_recharge", Vec::new()).with_capability("me.recharge")
}

pub(crate) fn render_me_usdt(ctx: &BotRuntimeContext) -> PageView {
    render_me_usdt_inner(ctx, None)
}

/// 广告订单专用充值金额页：复用同一 USDT 金额页，仅在回调与返回按钮上携带订单号。
pub(crate) fn render_me_usdt_for_order(ctx: &BotRuntimeContext, order_id: i64) -> PageView {
    render_me_usdt_inner(ctx, Some(order_id))
}

fn render_me_usdt_inner(ctx: &BotRuntimeContext, order_id: Option<i64>) -> PageView {
    let back_row = order_id.map(|id| {
        vec![me_cb("↩️ 返回订单", format!("a:ads.center:order:{id}"))]
    });
    let Some(pay) = &ctx.payment else {
        return tpl_view(
            ctx,
            "me_usdt",
            &[("充值说明", "⚠️ 当前实例未配置在线支付，请联系管理员手动充值。".to_string())],
            back_row.into_iter().collect(),
        )
        .with_capability("me.recharge");
    };
    let p = pay.provider();
    let s = pay.settings();
    let suffix = order_id.map(|id| format!(":{id}")).unwrap_or_default();
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    for cents in [1000_i64, 5000, 10000] {
        if cents >= s.min_cents && cents <= s.max_cents {
            rows.push(vec![me_cb(
                format!("💳 充值 {}", cents / 100),
                format!("a:me.recharge:{cents}{suffix}"),
            )]);
        }
    }
    rows.push(vec![me_cb(
        "✏️ 自定义金额",
        format!("a:me.recharge:custom{suffix}"),
    )]);
    if let Some(row) = back_row {
        rows.push(row);
    }
    let detail = format!(
        "支持 {} / {}\n单笔 {} – {} USDT\n支付成功后自动到账。\n\n请选择充值金额：",
        p.token().to_uppercase(),
        p.network(),
        fmt_usdt2(s.min_cents),
        fmt_usdt2(s.max_cents)
    );
    tpl_view(ctx, "me_usdt", &[("充值说明", detail)], rows).with_capability("me.recharge")
}

/// 广告订单专用存款方式页：复用 `me_recharge` 模板，入口携带订单号，返回回到订单确认页。
pub(crate) fn render_ad_order_recharge(order_id: i64) -> PageView {
    let rows = vec![
        vec![ButtonSpec::callback(
            "⚪ USDT (TRC20)",
            format!("a:me.recharge:usdt:{order_id}"),
        )],
        vec![ButtonSpec::callback(
            "💰 Okpay 付款",
            format!("a:ads.center:recharge:okpay:{order_id}"),
        )],
        vec![ButtonSpec::callback(
            "↩️ 返回订单",
            format!("a:ads.center:order:{order_id}"),
        )],
    ];
    static_tpl_view("me_recharge", rows).with_capability("ads.center")
}

fn ad_center_back_cb(kind: &str) -> String {
    if ad_kind_valid(kind) {
        format!("a:ads.center:{kind}")
    } else {
        "a:ads.center".to_string()
    }
}

/// 统一广告订单确认页：订单号 / 类型 / 价格 / 说明 / 营销余额 + 余额感知按钮。
/// 待支付且余额充足 → 立即支付；余额不足 → 立即充值（充值后返回本页刷新）。
pub(crate) async fn render_ad_order_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    order_id: i64,
) -> Option<PageView> {
    let order = ctx
        .engine
        .storage
        .get_ad_order(order_id)
        .await
        .ok()
        .flatten()?;
    if order.owner_tg_uid != uid {
        return None;
    }
    let wallet = ctx.engine.storage.get_wallet(uid).await.unwrap_or_default();
    let mut text = format!(
        "🧾 <b>订单确认</b>\n\n订单编号：<code>#{}</code>\n广告位：{}\n类型：{}\n标题：{}\n",
        order.id,
        html_escape(&order.slot_name),
        html_escape(ad_kind_label(&order.kind)),
        html_escape(&order.title),
    );
    if !order.target_url.trim().is_empty() {
        text.push_str(&format!("链接：{}\n", html_escape(&order.target_url)));
    }
    if order.kind == AD_KIND_KEYWORD_RANK {
        if let Some(rank) = order.rank_position {
            text.push_str(&format!("名次：{}\n", rank_emoji(rank)));
        }
    }
    if !order.keyword.trim().is_empty() {
        let mode = if order.match_mode == "exact" { "精确匹配" } else { "模糊匹配" };
        text.push_str(&format!(
            "关键词：{}（{mode}）\n",
            html_escape(order.keyword.trim())
        ));
    } else if ad_kind_uses_keyword(&order.kind) {
        text.push_str("关键词：全站投放\n");
    }
    if ad_kind_is_external(&order.kind) {
        text.push_str(&format!("投放目标：{}\n", html_escape(&order.target_chat)));
        if !order.content.trim().is_empty() {
            text.push_str(&format!("广告文案：{}\n", html_escape(order.content.trim())));
        }
    }
    text.push_str(&format!("投放时长：{} 天\n", order.duration_days));
    text.push_str(&format!(
        "应付金额：<code>{} USDT</code>\n当前营销余额：<code>{} USDT</code>\n",
        fmt_usdt2(order.price_cents),
        fmt_usdt2(wallet.ad_balance_cents),
    ));

    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    if order.status == AD_ORDER_PENDING_PAYMENT {
        let shortfall = (order.price_cents - wallet.ad_balance_cents).max(0);
        if shortfall > 0 {
            text.push_str(&format!(
                "\n当前状态：待支付\n余额不足，还差 <code>{} USDT</code>。充值完成后返回本页即可支付。",
                fmt_usdt2(shortfall)
            ));
            rows.push(vec![ButtonSpec::callback(
                "💳 立即充值",
                format!("a:ads.center:recharge:{}", order.id),
            )]);
        } else {
            text.push_str("\n当前状态：待支付\n余额充足，点击「立即支付」完成扣款并提交审核。");
            rows.push(vec![ButtonSpec::callback(
                format!("✅ 立即支付 {} USDT", fmt_usdt2(order.price_cents)),
                format!("a:ads.center:pay:{}", order.id),
            )]);
        }
        text.push_str("\n\n支付后进入人工审核；驳回时全额退回营销余额。");
    } else {
        text.push_str(&format!(
            "\n当前状态：{}\n",
            html_escape(ad_order_status_label(&order.status))
        ));
        if order.status == AD_ORDER_PENDING_REVIEW {
            text.push_str("✅ 已完成支付，等待管理员审核；驳回时全额退回营销余额。");
            if order.kind == AD_KIND_KEYWORD_RANK && order.target_url.trim().is_empty() {
                text.push_str("\n\n关键词排名订单已支付；请点击下方「编辑创意」补全投放链接后进入审核。");
            }
        }
    }
    if matches!(order.status.as_str(), AD_ORDER_PENDING_PAYMENT | AD_ORDER_PENDING_REVIEW) {
        rows.push(vec![ButtonSpec::callback(
            "✏️ 编辑创意",
            format!("a:ads.center:creative:{}", order.id),
        )]);
    }
    rows.push(vec![
        ButtonSpec::callback("🔄 刷新", format!("a:ads.center:order:{}", order.id)),
        ButtonSpec::callback("↩️ 返回", ad_center_back_cb(&order.kind)),
    ]);
    Some(view(text, rows).with_capability("ads.center"))
}

/// 邀请链接：统一由 TrafficLinkBuilder 签发 referral token（预览模式回退展示用途 URL，不写库）。
async fn referral_link(ctx: &BotRuntimeContext, uid: i64) -> String {
    let builder = crate::render_frame::live_link_builder(ctx);
    match builder.referral_deep_link(uid, EntryKind::DeepLink).await {
        Ok(Some(link)) => link,
        _ => format!("https://t.me/{}?start=preview_invite_{}", ctx.endpoint.username, uid),
    }
}

pub(crate) async fn render_me_invite(
    ctx: &BotRuntimeContext,
    uid: i64,
    back_cb: &str,
) -> PageView {
    let a = me_assets(ctx, uid).await;
    let link = referral_link(ctx, uid).await;
    let share_text = ctx.brand.share_text();
    let tg_share = format!(
        "https://t.me/share/url?url={}&text={}",
        pct_encode(&link),
        pct_encode(&share_text)
    );
    let x_share = format!(
        "https://twitter.com/intent/tweet?url={}&text={}",
        pct_encode(&link),
        pct_encode(&share_text)
    );
    let _ = back_cb;
    let rules = load_rules(ctx.engine.storage.as_ref()).await.unwrap_or_default();
    let reward_balance = reward_wallet_cents(ctx, uid).await;
    let estimate = estimate_today_search_reward_cents(
        ctx.engine.storage.as_ref(),
        &rules,
        uid,
        Utc::now(),
    )
    .await
    .unwrap_or(0);
    let estimate_text = if estimate > 0 {
        format!("{}（次日发放到奖励余额）", fmt_usdt4(estimate))
    } else {
        "0（次日发放到奖励余额）".to_string()
    };
    let rows = vec![
        vec![me_url("📨 电报分享 ↗", &tg_share), me_url("𝕏 分享到 X ↗", &x_share)],
    ];
    tpl_view(
        ctx,
        "me_invite",
        &[
            ("奖励余额", fmt_usdt4(reward_balance)),
            ("今日预估收益", estimate_text),
            ("群主收益余额", fmt_usdt4(a.wallet.earning_balance_cents)),
            ("邀请链接", html_escape(&link)),
            ("一级邀请奖励", fmt_usdt4(rules.invite.l1_cents)),
            ("二级邀请奖励", fmt_usdt4(rules.invite.l2_cents)),
            ("一级搜索返佣", fmt_usdt4(rules.invite.search_l1_per_valid_cents)),
            ("二级搜索返佣", fmt_usdt4(rules.invite.search_l2_per_valid_cents)),
        ],
        rows,
    )
    .with_capability("me.invite")
}

pub(crate) async fn growth_state(ctx: &BotRuntimeContext, chat_id: i64) -> serde_json::Value {
    ctx.engine
        .storage
        .get_setting(&format!("group_growth:{}", chat_id))
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| serde_json::json!({}))
}

pub(crate) async fn growth_flag(ctx: &BotRuntimeContext, chat_id: i64, key: &str) -> bool {
    growth_state(ctx, chat_id)
        .await
        .get(key)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub(crate) async fn set_growth_flag(ctx: &BotRuntimeContext, chat_id: i64, key: &str, value: bool) -> bool {
    let sk = format!("group_growth:{}", chat_id);
    let mut cur = growth_state(ctx, chat_id).await;
    if !cur.is_object() {
        cur = serde_json::json!({});
    }
    cur[key] = serde_json::json!(value);
    if key == "self_recommend" && value {
        if cur.get("self_recommend_interval_days").and_then(|v| v.as_i64()).unwrap_or(0) <= 0 {
            cur["self_recommend_interval_days"] = serde_json::json!(1);
        }
    }
    ctx.engine.storage.put_setting(&sk, &cur).await.is_ok()
}

pub(crate) struct GrowthSnapshot {
    indexed: usize,
    self_on: usize,
    mutual_on: usize,
    self_off_first: Option<String>,
    self_off_first_id: Option<i64>,
    recall: Vec<(i64, String, String, &'static str)>,
    self_sent: i64,
    self_score: f64,
    mutual_sent: i64,
    mutual_click: i64,
    similar_out: i64,
    similar_in: i64,
    assist: i64,
    share_search: i64,
    shareable: usize,
}

/// Bot 增长台的数据视图：与 MiniApp `/api/webapp/growth` 共用 `queries::owner_growth`。
pub(crate) async fn growth_snapshot(ctx: &BotRuntimeContext, uid: i64) -> GrowthSnapshot {
    let data = crate::queries::owner_growth(&ctx.engine, uid).await;
    let s = data.summary;
    let mut recall = Vec::new();
    for c in &data.chats {
        let is_channel = c.kind == "channel";
        let kind = if is_channel { "channel" } else { "group" };
        if !c.indexed {
            let reason = if is_channel {
                "频道待申请收录".to_string()
            } else {
                "群组收录人数待核验 · 满 50 人可申请收录".to_string()
            };
            recall.push((c.chat_id, c.title.clone(), reason, kind));
        } else if !c.self_recommend {
            recall.push((c.chat_id, c.title.clone(), "可开启自动自荐，先补基础曝光".to_string(), kind));
        } else if !c.mutual_push {
            recall.push((c.chat_id, c.title.clone(), "可开启互推，交换真实访客".to_string(), kind));
        }
    }
    let first_off = data.chats.iter().find(|c| !c.self_recommend);
    GrowthSnapshot {
        indexed: s.indexed,
        self_on: s.self_on,
        mutual_on: s.mutual_on,
        self_off_first: first_off.map(|c| c.title.clone()),
        self_off_first_id: first_off.map(|c| c.chat_id),
        recall,
        self_sent: s.self_sent,
        self_score: s.self_score,
        mutual_sent: s.mutual_sent,
        mutual_click: s.mutual_click,
        similar_out: s.similar_out,
        similar_in: s.similar_in,
        assist: s.assist,
        share_search: s.share_search,
        shareable: s.shareable,
    }
}
pub(crate) async fn render_me_growth(ctx: &BotRuntimeContext, uid: i64) -> PageView {
    let a = me_assets(ctx, uid).await;
    let snap = growth_snapshot(ctx, uid).await;
    let auto = a.owned.len().saturating_sub(snap.self_on);
    let first_off = snap.self_off_first.clone().unwrap_or_default();
    let first_html = html_escape(&first_off);
    let overview = format!(
        "管理资产：群组 {} · 频道 {}\n搜索流量：近7天曝光 0（群频道 0 · 频道内容 0）\n增长结果：相似推荐获得 {} 次点击 · 互推点击 {}\n增长动作：自动自荐 {} 次（默认每 1 天 1 次） · 互推 {} 次 · 助力 {}",
        a.groups.len(),
        a.channels.len(),
        snap.similar_in,
        snap.mutual_click,
        snap.self_on,
        snap.mutual_on,
        snap.assist
    );
    let mut diagnosis = format!(
        "待提交收录：{}\n待开通内容收录：0\n可开启自动自荐：{}\n可开启 {}互推：{}\n可分享助力链接：{}\n待召回对象：{}",
        a.owned.len().saturating_sub(snap.indexed),
        auto,
        ctx.brand.name,
        a.owned.len().saturating_sub(snap.mutual_on),
        snap.shareable,
        snap.recall.len()
    );
    if !first_off.is_empty() {
        diagnosis.push_str(&format!("\n例如：{}", first_html));
    }
    let next_step = if auto > 0 {
        let mut s_next = format!("下一步：有 {} 个 chat 可以开启自动自荐，先补基础曝光。", auto);
        if !first_off.is_empty() {
            s_next.push_str(&format!(
                "\n\n🎯 <b>优先推进对象</b>\n1. 自动自荐 · {}\n2. 助力分享 · {}\n\n已定位到「{}」，点击首个高亮按钮可直接处理。",
                first_html, first_html, first_html
            ));
        }
        s_next
    } else if a.owned.is_empty() {
        "下一步：添加群组或频道后，再开启自动自荐补充曝光。".to_string()
    } else {
        "下一步：当前没有待处理事项，保持运营节奏即可。".to_string()
    };
    let action_label = if first_off.is_empty() {
        if snap.self_on > 0 { "📣 关闭自动自荐".to_string() } else { "📣 开启自动自荐".to_string() }
    } else {
        format!("📣 为「{}」开启自荐", first_off)
    };
    let rows = vec![vec![me_cb(action_label, "a:growth.auto_self:toggle")]];
    tpl_view(
        ctx,
        "me_growth",
        &[
            ("经营总览", overview),
            ("经营诊断", diagnosis),
            ("下一步建议", next_step),
        ],
        rows,
    )
    .with_capability("me.growth")
}

pub(crate) async fn render_me_report(ctx: &BotRuntimeContext, uid: i64) -> PageView {
    let a = me_assets(ctx, uid).await;
    let snap = growth_snapshot(ctx, uid).await;
    let weekly_on = weekly_report_enabled(ctx, uid).await;
    let asset_stats = format!(
        "👥 群组资产：{}\n📣 频道资产：{}\n🟢 已开通内容收录频道：0\n🟢 已开启自动自荐：{}（群组 {} / 频道 {}）\n🤝 已开启 {}互推：{}",
        a.groups.len(),
        a.channels.len(),
        snap.self_on,
        a.groups.len().min(snap.self_on),
        snap.self_on.saturating_sub(a.groups.len()),
        ctx.brand.name,
        snap.mutual_on
    );
    let cumulative = format!(
        "自荐累计发送：{}\n自荐累计加分：{:.3}\n互推累计发送：{}\n互推去重点击：{}\n相似推荐带出点击：{}\n相似推荐获得点击：{}\n助力累计：{}\n搜索分享带来搜索：{}\n待召回对象：{}\n群运营周报：每周一，仅发群主\n\n📊 <b>近7天趋势</b>\n自动自荐：近7天 0 · 持平\n互推发送：近7天 0 · 持平\n互推点击：近7天 0 · 持平\n相似带出：近7天 0 · 持平\n相似获得：近7天 0 · 持平\n助力：近7天 0 · 持平\n搜索分享：近7天 0 · 持平",
        snap.self_sent,
        snap.self_score,
        snap.mutual_sent,
        snap.mutual_click,
        snap.similar_out,
        snap.similar_in,
        snap.assist,
        snap.share_search,
        snap.recall.len()
    );
    let priority = if !snap.recall.is_empty() {
        format!("📌 当前优先：有 {} 个 chat 待处理，先补基础曝光。", snap.recall.len())
    } else {
        "📌 当前优先：暂无待处理项。".to_string()
    };
    let top3 = if a.owned.is_empty() {
        "暂无数据".to_string()
    } else {
        let lines: Vec<String> = a
            .owned
            .iter()
            .take(3)
            .enumerate()
            .map(|(i, g)| {
                format!(
                    "{}. {} · 互推 {} / 相似带出 {} / 相似获得 {} / 助力 {}",
                    i + 1,
                    html_escape(&g.chat_title),
                    snap.mutual_on,
                    snap.similar_out,
                    snap.similar_in,
                    snap.assist
                )
            })
            .collect();
        lines.join("\n")
    };
    let weekly_label = if weekly_on { "🔕 关闭群周报" } else { "🔔 开启群周报" };
    let rows = vec![vec![me_cb(weekly_label, "a:me.report:weekly")]];
    tpl_view(
        ctx,
        "me_report",
        &[
            ("资产统计", asset_stats),
            ("累计数据", cumulative),
            ("当前优先", priority),
            ("当前带量前三", top3),
        ],
        rows,
    )
    .with_capability("me.report")
}

pub(crate) async fn render_me_recall(ctx: &BotRuntimeContext, uid: i64) -> PageView {
    let snap = growth_snapshot(ctx, uid).await;
    let recall_stats = format!("待召回对象: {}\n\n优先处理", snap.recall.len());
    let recall_list = if snap.recall.is_empty() {
        "暂无待召回对象。".to_string()
    } else {
        let lines: Vec<String> = snap
            .recall
            .iter()
            .enumerate()
            .map(|(i, (_id, title, reason, kind))| {
                let icon = if *kind == "channel" { "📣" } else { "👥" };
                format!(
                    "{}. {} {} · {}\n   ↳ {}。",
                    i + 1,
                    icon,
                    html_escape(title),
                    if *kind == "channel" { "频道" } else { "群组" },
                    html_escape(reason)
                )
            })
            .collect();
        lines.join("\n")
    };
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    for (i, (_id, title, _reason, kind)) in snap.recall.iter().take(6).enumerate() {
        rows.push(vec![me_cb(
            format!("{}. {}", i + 1, title),
            format!("a:me.assets:{}", kind),
        )]);
    }
    tpl_view(
        ctx,
        "me_recall",
        &[("待召回统计", recall_stats), ("召回列表", recall_list)],
        rows,
    )
    .with_capability("me.recall")
}

/// 官方频道用户名（兼容 `@name` / `t.me/name` / 完整链接），返回不含 @ 与域名的裸用户名。
fn official_channel_username(ctx: &BotRuntimeContext) -> String {
    ctx.brand
        .official_channel
        .trim()
        .trim_start_matches("https://t.me/")
        .trim_start_matches("http://t.me/")
        .trim_start_matches("t.me/")
        .trim_start_matches('@')
        .trim_end_matches('/')
        .to_string()
}

/// 推广任务奖励（昵称 / 简介 / 关注官方频道）：检查 Telegram 状态 → 统一收益引擎幂等入账。
pub(crate) async fn claim_promo_reward(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    uid: i64,
    kind: &str,
) -> String {
    let rules = load_rules(ctx.engine.storage.as_ref()).await.unwrap_or_default();
    let task_enabled = match kind {
        "badge" => rules.promo.enabled && rules.promo.badge_enabled,
        "bio" => rules.promo.enabled && rules.promo.bio_enabled,
        "follow" => rules.follow_channel.enabled,
        _ => return "未知奖励类型。".to_string(),
    };
    if !task_enabled {
        return match kind {
            "follow" => "关注官方频道奖励当前未开启。".to_string(),
            _ => "推广奖励当前未开启。".to_string(),
        };
    }
    let eligible = match kind {
        "badge" => {
            let chat = match bot.get_chat(ChatId(uid)).await {
                Ok(c) => c,
                Err(_) => return "无法读取 Telegram 资料，请稍后重试。".to_string(),
            };
            let mut name = chat.first_name().unwrap_or("").to_string();
            if let Some(last) = chat.last_name() {
                name.push(' ');
                name.push_str(last);
            }
            let lower = name.to_lowercase();
            lower.contains(&ctx.brand.name.to_lowercase()) || lower.contains(&ctx.brand.latin.to_lowercase())
        }
        "bio" => {
            let chat = match bot.get_chat(ChatId(uid)).await {
                Ok(c) => c,
                Err(_) => return "无法读取 Telegram 资料，请稍后重试。".to_string(),
            };
            let bio = chat.bio().unwrap_or("");
            let lower = bio.to_lowercase();
            lower.contains("t.me/")
                || lower.contains(&ctx.brand.name.to_lowercase())
                || lower.contains(&ctx.brand.latin.to_lowercase())
        }
        "follow" => {
            let name = official_channel_username(ctx);
            if name.is_empty() {
                return "尚未配置官方频道，请联系管理员。".to_string();
            }
            let channel = format!("@{name}");
            match bot
                .get_chat_member(Recipient::ChannelUsername(channel), UserId(uid as u64))
                .await
            {
                Ok(member) => matches!(
                    member.kind,
                    ChatMemberKind::Owner(_) | ChatMemberKind::Administrator(_) | ChatMemberKind::Member(_)
                ),
                Err(_) => return "无法确认关注状态，请先关注官方频道后再试。".to_string(),
            }
        }
        _ => return "未知奖励类型。".to_string(),
    };
    if !eligible {
        return match kind {
            "badge" => format!("暂未满足领取条件：请先把昵称加入「{}」后再领取。", ctx.brand.name),
            "bio" => "暂未满足领取条件：请先把邀请链接挂到个人简介后再领取。".to_string(),
            "follow" => "暂未满足领取条件：请先关注官方频道后再领取。".to_string(),
            _ => "暂未满足领取条件。".to_string(),
        };
    }
    let prior = ctx
        .engine
        .storage
        .count_earning_events(uid, TX_KIND_PROMO_REWARD, kind)
        .await
        .unwrap_or(0);
    let rand = Utc::now().timestamp_subsec_nanos();
    let Some(cents) = promo_reward_cents(&rules, kind, prior, rand) else {
        return "当前奖励金额未配置。".to_string();
    };
    let now = Utc::now();
    let day = beijing_day(now);
    let tx_id = format!("promo:{uid}:{kind}:{}", day_str(day));
    let memo = match kind {
        "badge" => "昵称推广奖励",
        "bio" => "简介推广奖励",
        "follow" => "关注官方频道奖励",
        _ => "推广奖励",
    };
    let req = EarningCreditRequest {
        beneficiary_uid: uid,
        amount_cents: cents,
        tx_kind: TX_KIND_PROMO_REWARD.to_string(),
        tx_id,
        memo: memo.to_string(),
        source_ref: kind.to_string(),
        earning_day: Some(day),
        user_daily_cap_cents: None,
        user_lifetime_cap_cents: None,
        global_daily_cap_cents: None,
    };
    match ctx.engine.storage.credit_earning(&req).await {
        Ok(EarningCreditOutcome::Credited) => {
            format!("✅ 已领取 {:.2} USDT，已计入联盟余额。", cents as f64 / 100.0)
        }
        Ok(EarningCreditOutcome::Duplicate) => "今日已领取，明天再来。".to_string(),
        Ok(EarningCreditOutcome::Capped) => "今日奖励额度已用完。".to_string(),
        Err(e) => format!("发放失败：{e}"),
    }
}

/// 推广奖励余额：昵称/简介/关注频道 + 邀请奖励 + 好友搜索返佣（账本衍生值）。
async fn reward_wallet_cents(ctx: &BotRuntimeContext, uid: i64) -> i64 {
    let totals = earning_totals_by_kind(ctx.engine.storage.as_ref(), uid)
        .await
        .unwrap_or_default();
    [TX_KIND_PROMO_REWARD, TX_KIND_INVITE_REWARD, TX_KIND_SEARCH_REWARD]
        .iter()
        .map(|kind| totals.get(*kind).copied().unwrap_or(0))
        .sum()
}

pub(crate) async fn render_me_assets(
    ctx: &BotRuntimeContext,
    uid: i64,
    kind: &str,
) -> PageView {
    let a = me_assets(ctx, uid).await;
    let is_channel = kind == "channel";
    let list = if is_channel { &a.channels } else { &a.groups };
    let asset_list = if list.is_empty() {
        "\n还没有管理中的群组或频道。".to_string()
    } else {
        let items: Vec<String> = list
            .iter()
            .take(20)
            .map(|g| {
                let uname = g
                    .chat_username
                    .as_deref()
                    .map(|u| format!(" (@{})", u))
                    .unwrap_or_default();
                format!("\n• {}{}", html_escape(&g.chat_title), html_escape(&uname))
            })
            .collect();
        items.join("")
    };
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    for g in list.iter().take(10) {
        rows.push(vec![ButtonSpec::callback(
            format!("✅ {}", short_button_label(&g.chat_title, 24)),
            format!("g:{}:view", g.chat_id),
        )]);
    }
    let add_url = if is_channel {
        format!("https://t.me/{}?startchannel=add", ctx.endpoint.username)
    } else {
        format!("https://t.me/{}?startgroup=add", ctx.endpoint.username)
    };
    if let Ok(url) = Url::parse(&add_url) {
        rows.push(vec![ButtonSpec::url(
            if is_channel { "➕ 添加新频道 ↗" } else { "➕ 添加新群组 ↗" },
            url.to_string(),
        )]);
    }
    let key = if is_channel { "me_assets_channel" } else { "me_assets_group" };
    let earning = fmt_usdt4(a.wallet.earning_balance_cents);
    let count = list.len().to_string();
    let mut vars: Vec<(&'static str, String)> = vec![("资产数量", count), ("资产列表", asset_list)];
    if is_channel {
        vars.push(("群主收益余额", earning));
    }
    tpl_view(ctx, key, &vars, rows).with_capability("me.assets")
}

/// 🏦 收益提现页：余额、门槛与申请入口（提交动作走 `a:wallet.withdraw:new` 的输入态）。
pub(crate) async fn render_wallet_withdraw(ctx: &BotRuntimeContext, uid: i64) -> PageView {
    let a = me_assets(ctx, uid).await;
    let min_usdt = ctx.withdraw_min_cents as f64 / 100.0;
    let text = format!(
        "🏦 <b>收益提现</b>\n\n可提现收益：<code>${:.2}</code> USDT\n单笔最低：<code>${:.2}</code>\n支持网络：USDT-TRC20 / TON\n\n• 提交后立即冻结对应收益\n• 管理员审核通过后打款\n• 群主收益按日结算，异常流量会在提现审核时复核",
        a.wallet.earning_balance_cents as f64 / 100.0,
        min_usdt
    );
    let rows = vec![
        vec![ButtonSpec::callback("💸 申请提现", "a:wallet.withdraw:new")],
        vec![ButtonSpec::callback("🏠 首页", "a:nav.start")],
    ];
    view(text, rows).with_capability("wallet.withdraw")
}


// ---------------------------------------------------------------------------
// 帮助中心（menu|help）
// ---------------------------------------------------------------------------

pub(crate) async fn render_help_home(ctx: &BotRuntimeContext) -> PageView {
    let bot = html_escape(&ctx.endpoint.username);
    tpl_view(ctx, "help", &[("机器人用户名", bot)], Vec::new()).with_capability("help.home")
}

pub(crate) async fn render_help_search(ctx: &BotRuntimeContext) -> PageView {
    let bot = html_escape(&ctx.endpoint.username);
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    let example = "电影";
    if let Some(url) = search_intent_link(ctx, example, "").await {
        rows.push(vec![ButtonSpec::url(format!("🔍 搜「{}」", example), url)]);
    }
    tpl_view(ctx, "help_search", &[("机器人用户名", bot)], rows).with_capability("help.home")
}

pub(crate) fn render_help_index(ctx: &BotRuntimeContext) -> PageView {
    tpl_view(ctx, "help_index", &[], Vec::new()).with_capability("help.home")
}

pub(crate) fn render_help_admin() -> PageView {
    static_tpl_view("help_admin", Vec::new()).with_capability("help.home")
}

pub(crate) fn render_help_growth(ctx: &BotRuntimeContext) -> PageView {
    tpl_view(ctx, "help_growth", &[], Vec::new()).with_capability("help.home")
}

pub(crate) fn render_help_commands(ctx: &BotRuntimeContext) -> PageView {
    tpl_view(ctx, "help_commands", &[], Vec::new()).with_capability("help.home")
}

pub(crate) fn render_help_announce(ctx: &BotRuntimeContext) -> PageView {
    tpl_view(ctx, "help_announce", &[], Vec::new()).with_capability("help.home")
}

// ---------------------------------------------------------------------------
// 赚钱（menu|earn）：奖励总览 + 个人简介 / 昵称奖励
// ---------------------------------------------------------------------------

pub(crate) async fn render_earn_home(ctx: &BotRuntimeContext, uid: i64) -> PageView {
    let link = referral_link(ctx, uid).await;
    // 分享入口由菜单树子节点（一键分享赚 USDT → earn_share 页）提供，页面不再重复拼一条 URL 按钮。
    tpl_view(ctx, "earn", &[("邀请链接", html_escape(&link))], Vec::new()).with_capability("earn.home")
}

pub(crate) fn render_earn_badge(ctx: &BotRuntimeContext) -> PageView {
    let rows = vec![vec![me_cb("🎁 领取奖励", "a:earn.badge:claim")]];
    tpl_view(ctx, "earn_badge", &[], rows).with_capability("earn.badge")
}

pub(crate) fn render_earn_bio(ctx: &BotRuntimeContext) -> PageView {
    let rows = vec![vec![me_cb("🎁 领取奖励", "a:earn.bio:claim")]];
    tpl_view(ctx, "earn_bio", &[], rows).with_capability("earn.bio")
}

pub(crate) async fn render_earn_follow(ctx: &BotRuntimeContext, uid: i64) -> PageView {
    let rules = load_rules(ctx.engine.storage.as_ref()).await.unwrap_or_default();
    let reward_balance = reward_wallet_cents(ctx, uid).await;
    let daily_text = if rules.follow_channel.daily_min_cents >= rules.follow_channel.daily_max_cents {
        fmt_usdt4(rules.follow_channel.daily_min_cents)
    } else {
        format!(
            "{} ~ {}",
            fmt_usdt4(rules.follow_channel.daily_min_cents),
            fmt_usdt4(rules.follow_channel.daily_max_cents)
        )
    };
    let mut rows = vec![vec![me_cb("🎁 领取奖励", "a:earn.follow:claim")]];
    let channel = official_channel_username(ctx);
    if !channel.is_empty() {
        if let Ok(url) = Url::parse(&format!("https://t.me/{channel}")) {
            rows.push(vec![ButtonSpec::url("📢 打开官方频道 ↗", url.to_string())]);
        }
    }
    tpl_view(
        ctx,
        "earn_follow",
        &[
            ("首次奖励", fmt_usdt4(rules.follow_channel.first_cents)),
            ("每日随机奖励", daily_text),
            ("奖励余额", fmt_usdt4(reward_balance)),
        ],
        rows,
    )
    .with_capability("earn.follow")
}

pub(crate) async fn render_earn_share(ctx: &BotRuntimeContext, uid: i64, back_cb: &str) -> PageView {
    let link = referral_link(ctx, uid).await;
    let share_text = ctx.brand.share_text();
    let tg_share = format!(
        "https://t.me/share/url?url={}&text={}",
        pct_encode(&link),
        pct_encode(&share_text)
    );
    let _ = back_cb;
    let rows = vec![vec![me_url("🎁 一键分享赚 USDT ↗", &tg_share)]];
    tpl_view(ctx, "earn_share", &[("邀请链接", html_escape(&link))], rows).with_capability("earn.invite")
}

/// 群管面板：Bot `/config` 与回调刷新共用，写入与 MiniApp 增长页同一份 `group_settings`。
pub(crate) fn render_group_config_page(ctx: &BotRuntimeContext, gs: &GroupSettings) -> PageView {
    let on = |v: bool| if v { "✅ 开启" } else { "❌ 关闭" };
    let mut text = String::new();
    text.push_str(&format!("🛡 <b>群管理 · {}</b>\n\n", html_escape(&gs.chat_title)));
    text.push_str(&format!("• 搜索分成归属（群主）UID：<code>{}</code>\n", gs.owner_tg_uid));
    text.push_str(&format!("• 群内搜索：{}\n", on(gs.search_enabled)));
    text.push_str(&format!(
        "• 触发方式：{}\n",
        if gs.trigger_mode == "all" { "所有消息" } else { "前缀（搜 / s）" }
    ));
    text.push_str(&format!("• 关键词上限：<code>{} 单位</code>\n", gs.search_max_units));
    text.push_str(&format!(
        "• 限速：<code>{} 次/分/人 · {} 次/分/群</code>\n",
        gs.search_rate_per_user_min, gs.search_rate_per_chat_min
    ));
    text.push_str(&format!(
        "• 自动清理：<code>{} 秒</code>\n",
        gs.auto_delete_secs
    ));
    text.push_str(&format!("• 允许公开收录：{}\n", on(gs.allow_public_index)));
    text.push_str(&format!("• 安全模式：{}\n", on(gs.safe_mode)));
    text.push_str(&format!("• 入群验证：{}\n", on(gs.captcha_enabled)));
    text.push_str(&format!(
        "• 欢迎消息：{}\n",
        if gs.welcome_config.is_some() { "✅ 已配置" } else { "❌ 未配置" }
    ));
    text.push_str(&format!("• 违禁词：<code>{} 项</code>", gs.shield_words.len()));
    let _ = &ctx.endpoint.username;

    let btn = |label: String, action: &str| {
        ButtonSpec::callback(label, format!("g:{}:{}", gs.chat_id, action))
    };
    let rows = vec![
        vec![
            btn(format!("🔍 群内搜索：{}", on(gs.search_enabled)), "search"),
            btn(
                format!(
                    "⚡ 触发：{}",
                    if gs.trigger_mode == "all" { "所有消息" } else { "前缀" }
                ),
                "trigger",
            ),
        ],
        vec![
            btn(format!("📣 公开收录：{}", on(gs.allow_public_index)), "index"),
            btn(format!("🛡 安全模式：{}", on(gs.safe_mode)), "safe"),
        ],
        vec![
            btn(format!("✅ 入群验证：{}", on(gs.captcha_enabled)), "captcha"),
            btn(
                format!(
                    "👋 欢迎消息：{}",
                    if gs.welcome_config.is_some() { "已配置" } else { "未配置" }
                ),
                "welcome",
            ),
        ],
        vec![ButtonSpec::callback("🏠 首页", "a:nav.start")],
    ];
    view(text, rows).with_capability("group.settings")
}
/// 克隆机器人（根菜单最后一行）：参考模板文案 + 可点击链接；
/// 不再单独渲染「开始克隆」按钮与第二层提示页：用户转发 @BotFather Token 消息即自动进入绑定流程。
pub(crate) fn render_me_clone_bot(ctx: &BotRuntimeContext) -> PageView {
    let vars: Vec<(&'static str, String)> = crate::sub_bot::clone_bot_page_vars(&ctx.endpoint.username)
        .into_iter()
        .collect();
    tpl_view(ctx, "me_clone_bot", &vars, Vec::new()).with_capability("bot.clone")
}

/// 内置动态页面渲染器（文本 + 默认键盘）；由 menu_items 的 kind=builtin 节点引用。
pub(crate) async fn render_builtin_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
    page: &str,
    back_cb: &str,
) -> Option<PageView> {
    match page {
        "me_overview" => Some(render_me_overview(ctx, uid, display_name).await),
        "me_marketing" => Some(render_me_marketing(ctx, uid).await),
        "me_bills" => Some(render_me_bills(ctx, uid).await),
        "me_recharge" => Some(render_me_recharge(back_cb)),
        "me_usdt" => Some(render_me_usdt(ctx)),
        "me_invite" | "earn_invite" => Some(render_me_invite(ctx, uid, back_cb).await),
        "me_growth" => Some(render_me_growth(ctx, uid).await),
        "me_report" => Some(render_me_report(ctx, uid).await),
        "me_recall" => Some(render_me_recall(ctx, uid).await),
        "me_assets_group" => Some(render_me_assets(ctx, uid, "group").await),
        "me_assets_channel" => Some(render_me_assets(ctx, uid, "channel").await),
        "me_clone_bot" => Some(render_me_clone_bot(ctx)),
        "help" => Some(render_help_home(ctx).await),
        "help_search" => Some(render_help_search(ctx).await),
        "help_index" => Some(render_help_index(ctx)),
        "help_admin" => Some(render_help_admin()),
        "help_growth" => Some(render_help_growth(ctx)),
        "help_commands" => Some(render_help_commands(ctx)),
        "help_announce" => Some(render_help_announce(ctx)),
        "earn" => Some(render_earn_home(ctx, uid).await),
        "earn_share" => Some(render_earn_share(ctx, uid, back_cb).await),
        "earn_badge" => Some(render_earn_badge(ctx)),
        "earn_bio" => Some(render_earn_bio(ctx)),
        "earn_follow" => Some(render_earn_follow(ctx, uid).await),
        _ => None,
    }
}


/// 🔥 热搜（menu|hot）：展示当前时间窗的热搜词 + 5 个时间窗筛选按钮
/// （今天 / 近三天 / 近七天 / 近一月 / 近三月，默认近三天）。
/// 关键词按钮走 /start q_<token> 深链，点一下直接发起搜索。
pub(crate) async fn render_hot_page(
    ctx: &BotRuntimeContext,
    window: HotWindow,
) -> PageView {
    let hot = crate::queries::hot_keywords(&ctx.engine, window, 10).await.keywords;

    let mut hot_text = String::new();
    if hot.is_empty() {
        let fallback = ctx.engine.storage.list_keywords(10).await.unwrap_or_default();
        if fallback.is_empty() {
            hot_text.push_str("该时间窗暂无搜索记录。\n直接发送关键词即可搜索。");
        } else {
            hot_text.push_str("暂无搜索记录，先看看运营配置热词：\n");
            for (i, k) in fallback.iter().enumerate() {
                hot_text.push_str(&format!("{}. {} · {}次\n", i + 1, k.title, k.sea));
            }
            hot_text = hot_text.trim_end_matches('\n').to_string();
        }
    } else {
        for (i, r) in hot.iter().enumerate() {
            let mark = match r.trend.as_deref() {
                Some("new") => " 🆕",
                Some("up") => " ↑",
                Some("hot") => " 🔥",
                _ => "",
            };
            hot_text.push_str(&format!("{}. {} · {}次{}\n", i + 1, r.keyword, r.count, mark));
        }
        hot_text = hot_text.trim_end_matches('\n').to_string();
    }

    let mut kb_rows: Vec<Vec<ButtonSpec>> = Vec::new();
    kb_rows.push(
        HotWindow::ALL
            .iter()
            .map(|w| {
                let label = if *w == window {
                    format!("{}✓", w.label())
                } else {
                    w.label().to_string()
                };
                ButtonSpec::callback(label, format!("a:hot.window:{}", w.code()))
            })
            .collect(),
    );
    let mut kw_row: Vec<ButtonSpec> = Vec::new();
    for (i, r) in hot.iter().enumerate() {
        if let Some(url) = search_intent_link(ctx, &r.keyword, "").await {
            kw_row.push(ButtonSpec::url(
                format!("{}. {}", i + 1, truncate_chars(&r.keyword, 22)),
                url,
            ));
            if kw_row.len() == 2 {
                kb_rows.push(std::mem::take(&mut kw_row));
            }
        }
    }
    if !kw_row.is_empty() {
        kb_rows.push(kw_row);
    }
    kb_rows.push(vec![ButtonSpec::callback("🔙 返回菜单", "a:nav.start")]);
    tpl_view(
        ctx,
        "hot_keywords",
        &[("时间窗", window.label().to_string()), ("热搜词列表", hot_text)],
        kb_rows,
    )
    .with_capability("hot.window")
}




















/// 互推承接落地卡：与 HUTUI 截图同构（来源上下文 / 目标卡 / 社会证明 / 主 CTA / 首页兜底）。
/// 只消费 `traffic_tokens` 的数据，不单独维护计数；CTA 的 URL 由交付层统一换成新的 traffic token。
pub(crate) fn render_interpush_landing(token: &TrafficToken) -> PageView {
    let meta = &token.meta;
    let get = |k: &str| meta.get(k).and_then(|v| v.as_str()).unwrap_or("");
    let title = {
        let v = get("title");
        if v.is_empty() { "推荐频道/群组" } else { v }
    };
    let kind = get("kind");
    let members = meta
        .get("member_count")
        .and_then(|v| v.as_i64())
        .unwrap_or(0);
    let category = get("category");
    let social = get("social_proof");
    let source = get("source_title");
    let target_url = if !token.target_url.trim().is_empty() {
        token.target_url.trim()
    } else {
        get("target_url")
    };
    let kind_label = if kind == "group" { "👥 群组" } else { "📢 频道" };
    let mut html = String::new();
    if !source.is_empty() {
        html.push_str(&format!("来自 <i>{}</i>\n\n", escape_html(source)));
    }
    html.push_str("🤝 <b>为你推荐</b>\n\n");
    html.push_str(&format!("<b>{}</b>\n{}", escape_html(title), kind_label));
    if members > 0 {
        html.push_str(&format!(" · {} 人", format_count(members)));
    }
    if !category.is_empty() {
        html.push_str(&format!(" · {}", escape_html(category)));
    }
    if !social.is_empty() {
        html.push_str(&format!("\n🔥 {}", escape_html(social)));
    } else {
        html.push_str("\n🔥 已有用户从这里进入");
    }
    html.push_str("\n\n👇 点击标题或下方按钮一键进入");
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    if !target_url.is_empty() {
        if let Ok(url) = url::Url::parse(target_url) {
            rows.push(vec![ButtonSpec::url(
                format!("👉 进入「{}」", truncate_chars(title, 20)),
                url.to_string(),
            )]);
        }
    }
    rows.push(vec![ButtonSpec::callback("🏠 首页", "a:nav.start")]);
    view(html, rows).with_capability("interpush.landing")
}
