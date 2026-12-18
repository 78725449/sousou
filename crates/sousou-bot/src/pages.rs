//! Builtin 页面渲染器：只负责把能力数据渲染成页面内容。
//! 暂时沿用 `(text, keyboard)` 旧签名，后续由 `PageView` 契约逐步替换；
//! Telegram / MiniApp / 后台编排三个适配器共享同一批能力数据。

use crate::handlers::{html_escape, truncate_chars, BotRuntimeContext, TgBot};
use crate::page_view::{ButtonSpec, PageView};
use crate::render::{escape_html, query_token};
use chrono::Utc;
use sousou_core::*;
use teloxide::prelude::*;
use teloxide::sugar::request::RequestLinkPreviewExt;
use teloxide::types::{ChatId, InlineKeyboardMarkup, ParseMode};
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
    BuiltinPageSpec { key: "me_marketing", title: "我的 · 营销中心", group: "我的", description: "广告类型入口与搜索活跃数据", admin_route: Some("#ads-list") },
    BuiltinPageSpec { key: "me_bills", title: "我的 · 历史账单", group: "我的", description: "用户最近充值订单", admin_route: Some("#payments") },
    BuiltinPageSpec { key: "me_recharge", title: "我的 · 充值方式", group: "我的", description: "充值方式选择页（USDT/Okpay 由子节点提供）", admin_route: Some("#payment-channels") },
    BuiltinPageSpec { key: "me_usdt", title: "我的 · USDT 充值", group: "我的", description: "USDT-TRC20 金额选择与下单入口", admin_route: Some("#payment-channels") },
    BuiltinPageSpec { key: "me_invite", title: "我的 · 邀请好友", group: "我的", description: "邀请链接、分享按钮与奖励说明", admin_route: None },
    BuiltinPageSpec { key: "me_growth", title: "我的 · 增长台", group: "增长", description: "经营总览/诊断/唯一下一步", admin_route: None },
    BuiltinPageSpec { key: "me_report", title: "增长 · 增长报表", group: "增长", description: "群频道资产、累计数据与趋势", admin_route: None },
    BuiltinPageSpec { key: "me_recall", title: "增长 · 召回提醒", group: "增长", description: "待召回对象与优先处理项", admin_route: None },
    BuiltinPageSpec { key: "me_assets_group", title: "群组管理", group: "资产", description: "我的群组列表 + 添加新群组 + 群设置入口", admin_route: Some("#collection") },
    BuiltinPageSpec { key: "me_assets_channel", title: "频道管理", group: "资产", description: "我的频道列表 + 添加新频道 + 频道设置入口", admin_route: Some("#collection") },
    BuiltinPageSpec { key: "me_clone_bot", title: "我的 · 克隆机器人", group: "我的", description: "通过 @BotFather Token 创建用户克隆 BOT（对话内授权）", admin_route: Some("#sub-bots") },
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
/// 🧭 发现领域及关键词（Miniapp 发现页左侧领域导航与 Bot「发现」共用）。
/// 发现领域的热度来源：近三天热搜池（先有搜索计数，再有领域归属）。
pub(crate) async fn discover_hot_clusters(
    ctx: &BotRuntimeContext,
) -> (Vec<sousou_core::discover::DomainCluster>, Vec<(String, i64)>) {
    let data = crate::queries::discover_domains(&ctx.engine, HotWindow::ThreeDays, 6).await;
    (data.clusters, data.unmatched)
}
/// 🧭 发现首页（menu|discover）：领域来自热搜词的聚类，按热度总量排序；
/// 未归类的热搜词进入「新热词」桶。
pub(crate) async fn render_discover_categories(ctx: &BotRuntimeContext) -> PageView {
    let (clusters, _unmatched) = discover_hot_clusters(ctx).await;
    let hint = if clusters.is_empty() {
        "暂无分类，请在后台「热搜管理 → 内容分类」创建。".to_string()
    } else {
        "点击领域查看关键词：".to_string()
    };
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    let mut row: Vec<ButtonSpec> = Vec::new();
    for (idx, c) in clusters.iter().enumerate() {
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
    tpl_view(ctx, "category_list", &[("分类提示", hint)], rows).with_capability("discover.categories")
}

/// 🧭 领域关键词（menu|discover|<idx> / menu|discover|new）：
/// 热搜词在前（按热度），策展词表兜底；点关键词才真正执行搜索。
pub(crate) async fn render_discover_keywords(
    ctx: &BotRuntimeContext,
    sel: Option<usize>,
) -> PageView {
    let (clusters, unmatched) = discover_hot_clusters(ctx).await;
    let mut words: Vec<String> = Vec::new();
    let text = match sel {
        None => {
            for (k, _) in &unmatched {
                words.push(k.clone());
            }
            "🔥 新热词\n\n尚未归类的热搜词，下一个领域就从这里长出来：\n\n点击关键词即可搜索：".to_string()
        }
        Some(i) => {
            let Some(c) = clusters.get(i) else {
                return render_discover_categories(ctx).await;
            };
            for (k, _) in &c.hot {
                words.push(k.clone());
            }
            for kw in &c.catalog {
                if !words.iter().any(|w| w == kw) {
                    words.push(kw.clone());
                }
            }
            format!(
                "🧭 {} {}\n\n热搜词按热度排序，分类词表作为补充。\n\n点击关键词即可搜索：",
                c.emoji, c.name
            )
        }
    };
    words.truncate(12);
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    let mut row: Vec<ButtonSpec> = Vec::new();
    for kw in words {
        let token = query_token(&kw);
        if ctx.engine.storage.put_query_token(&token, &kw).await.is_err() {
            continue;
        }
        if let Ok(url) = Url::parse(&format!(
            "https://t.me/{}?start=q_{}",
            ctx.endpoint.username, token
        )) {
            row.push(ButtonSpec::url(kw, url.to_string()));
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

pub(crate) async fn render_rank_overview(ctx: &BotRuntimeContext) -> PageView {
    let defs = ordered_ranking_defs(&ctx.engine.storage.list_ranking_defs().await.unwrap_or_default());
    let mut sections: Vec<String> = Vec::new();
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    let mut btn_row: Vec<ButtonSpec> = Vec::new();
    for d in &defs {
        let items = ctx
            .engine
            .storage
            .get_ranking_snapshot(&d.key)
            .await
            .ok()
            .flatten()
            .and_then(|s| s.items.as_array().cloned())
            .unwrap_or_default();
        let mut sec = format!("<b>{} {}</b>\n", rank_board_icon(&d.key), escape_html(&d.title));
        if items.is_empty() {
            sec.push_str("暂无达标榜单数据");
        } else {
            let lines: Vec<String> = items
                .iter()
                .take(3)
                .enumerate()
                .map(|(i, it)| {
                    let title = rank_item_title(it);
                    format!("{}. {}", i + 1, escape_html(if title.is_empty() { "—" } else { title.as_str() }))
                })
                .collect();
            sec.push_str(&lines.join("\n"));
        }
        sections.push(sec);
        btn_row.push(ButtonSpec::callback(
            format!("{} {}", rank_board_icon(&d.key), d.title),
            format!("a:ranking.board:{}", d.key),
        ));
        if btn_row.len() == 2 {
            rows.push(std::mem::take(&mut btn_row));
        }
    }
    if !btn_row.is_empty() {
        rows.push(btn_row);
    }
    rows.push(vec![ButtonSpec::callback("🔙 返回", "a:nav.start")]);
    tpl_view(ctx, "ranking_index", &[("榜单总览", sections.join("\n\n"))], rows)
        .with_capability("ranking.overview")
}

pub(crate) async fn render_rank_board(ctx: &BotRuntimeContext, key: &str) -> PageView {
    let defs = ordered_ranking_defs(&ctx.engine.storage.list_ranking_defs().await.unwrap_or_default());
    let Some(def) = defs.iter().find(|d| d.key == key) else {
        return render_rank_overview(ctx).await;
    };
    let items = ctx
        .engine
        .storage
        .get_ranking_snapshot(&def.key)
        .await
        .ok()
        .flatten()
        .and_then(|s| s.items.as_array().cloned())
        .unwrap_or_default();
    let board_title = format!("{} {}", rank_board_icon(&def.key), escape_html(&def.title));
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    let entries_text = if items.is_empty() {
        "暂无达标榜单数据".to_string()
    } else {
        let mut lines: Vec<String> = Vec::new();
        for (i, it) in items.iter().take(10).enumerate() {
            let title = rank_item_title(it);
            let title_disp = if title.is_empty() {
                format!("条目 {}", i + 1)
            } else {
                title.clone()
            };
            let sub = rank_item_sub(it, &def.key);
            let mut line = format!("{}. <b>{}</b>", i + 1, escape_html(&title_disp));
            if !sub.is_empty() {
                line.push_str(&format!("\n   <i>{}</i>", escape_html(&sub)));
            }
            lines.push(line);
            if i < 5 && !title.is_empty() {
                let token = query_token(&title);
                if ctx.engine.storage.put_query_token(&token, &title).await.is_ok() {
                    rows.push(vec![ButtonSpec::callback(
                        format!("🔎 {}", short_button_label(&title_disp, 18)),
                        format!("s:{token}:all:all:rel:1:all:0"),
                    )]);
                }
            }
        }
        lines.join("\n")
    };
    rows.push(vec![
        ButtonSpec::callback("🔙 返回榜单", "a:ranking.overview"),
        ButtonSpec::callback("🏠 首页", "a:nav.start"),
    ]);
    tpl_view(
        ctx,
        "ranking_board",
        &[("榜单标题", board_title), ("榜单条目", entries_text)],
        rows,
    )
    .with_capability("ranking.board")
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
    let Some(pay) = &ctx.payment else {
        return tpl_view(
            ctx,
            "me_usdt",
            &[("充值说明", "⚠️ 当前实例未配置在线支付，请联系管理员手动充值。".to_string())],
            Vec::new(),
        )
        .with_capability("me.recharge");
    };
    let p = pay.provider();
    let s = pay.settings();
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    for cents in [1000_i64, 5000, 10000] {
        if cents >= s.min_cents && cents <= s.max_cents {
            rows.push(vec![me_cb(format!("💳 充值 {}", cents / 100), format!("a:me.recharge:{}", cents))]);
        }
    }
    rows.push(vec![me_cb("✏️ 自定义金额", "a:me.recharge:custom")]);
    let detail = format!(
        "支持 {} / {}\n单笔 {} – {} USDT\n支付成功后自动到账。\n\n请选择充值金额：",
        p.token().to_uppercase(),
        p.network(),
        fmt_usdt2(s.min_cents),
        fmt_usdt2(s.max_cents)
    );
    tpl_view(ctx, "me_usdt", &[("充值说明", detail)], rows).with_capability("me.recharge")
}

pub(crate) async fn render_me_invite(
    ctx: &BotRuntimeContext,
    uid: i64,
    back_cb: &str,
) -> PageView {
    let a = me_assets(ctx, uid).await;
    let link = format!("https://t.me/{}?start=a_{}", ctx.endpoint.username, uid);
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
    let rows = vec![
        vec![me_url("📨 电报分享 ↗", &tg_share), me_url("𝕏 分享到 X ↗", &x_share)],
    ];
    tpl_view(
        ctx,
        "me_invite",
        &[
            ("奖励余额", "0.0000".to_string()),
            ("今日预估收益", "0（次日发放到奖励余额）".to_string()),
            ("群主收益余额", fmt_usdt4(a.wallet.earning_balance_cents)),
            ("邀请链接", html_escape(&link)),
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

/// 昵称 / 简介推广奖励领取：检查 Telegram 资料 → 每日一次 → 记账入联盟余额。
pub(crate) async fn claim_promo_reward(
    bot: &TgBot,
    ctx: &BotRuntimeContext,
    uid: i64,
    kind: &str,
) -> String {
    let chat = match bot.get_chat(ChatId(uid)).await {
        Ok(c) => c,
        Err(_) => return "无法读取 Telegram 资料，请稍后重试。".to_string(),
    };
    let eligible = if kind == "badge" {
        let mut name = chat.first_name().unwrap_or("").to_string();
        if let Some(last) = chat.last_name() {
            name.push(' ');
            name.push_str(last);
        }
        let lower = name.to_lowercase();
        lower.contains(&ctx.brand.name.to_lowercase()) || lower.contains(&ctx.brand.latin.to_lowercase())
    } else {
        let bio = chat.bio().unwrap_or("");
        let lower = bio.to_lowercase();
        lower.contains("t.me/") || lower.contains(&ctx.brand.name.to_lowercase()) || lower.contains(&ctx.brand.latin.to_lowercase())
    };
    if !eligible {
        return if kind == "badge" {
            format!("暂未满足领取条件：请先把昵称加入「{}」后再领取。", ctx.brand.name)
        } else {
            "暂未满足领取条件：请先把邀请链接挂到个人简介后再领取。".to_string()
        };
    }
    let tz = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
    let today = Utc::now().with_timezone(&tz).format("%Y-%m-%d").to_string();
    let key = format!("promo_reward:{}", uid);
    let mut cur = ctx
        .engine
        .storage
        .get_setting(&key)
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| serde_json::json!({}));
    if !cur.is_object() {
        cur = serde_json::json!({});
    }
    let last_key = format!("{kind}_last");
    let claims_key = format!("{kind}_claims");
    if cur.get(&last_key).and_then(|v| v.as_str()) == Some(today.as_str()) {
        return "今日已领取，明天再来。".to_string();
    }
    let claims = cur.get(&claims_key).and_then(|v| v.as_i64()).unwrap_or(0);
    let cents: i64 = if claims == 0 {
        50
    } else {
        (Utc::now().timestamp_subsec_nanos() as i64 % 5) + 1
    };
    let tx_id = format!("promo:{uid}:{kind}:{today}");
    let memo = if kind == "badge" { "昵称推广奖励" } else { "简介推广奖励" };
    match ctx
        .engine
        .storage
        .adjust_wallet(uid, BalanceKind::Earning, cents, &tx_id, memo)
        .await
    {
        Ok(_) => {}
        Err(e) => return format!("发放失败：{e}"),
    }
    cur[&last_key] = serde_json::json!(today);
    cur[&claims_key] = serde_json::json!(claims + 1);
    let _ = ctx.engine.storage.put_setting(&key, &cur).await;
    format!("✅ 已领取 {:.2} USDT，已计入联盟余额。", cents as f64 / 100.0)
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
    let token = query_token(example);
    if ctx.engine.storage.put_query_token(&token, example).await.is_ok() {
        if let Ok(url) = Url::parse(&format!("https://t.me/{}?start=q_{}", ctx.endpoint.username, token)) {
            rows.push(vec![ButtonSpec::url(format!("🔍 搜「{}」", example), url.to_string())]);
        }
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
    let link = format!("https://t.me/{}?start=a_{}", ctx.endpoint.username, uid);
    let share_text = ctx.brand.share_text();
    let tg_share = format!(
        "https://t.me/share/url?url={}&text={}",
        pct_encode(&link),
        pct_encode(&share_text)
    );
    let rows = vec![vec![me_url("🎁 一键分享赚 USDT ↗", &tg_share)]];
    tpl_view(ctx, "earn", &[("邀请链接", html_escape(&link))], rows).with_capability("earn.home")
}

pub(crate) fn render_earn_badge(ctx: &BotRuntimeContext) -> PageView {
    let rows = vec![vec![me_cb("🎁 领取奖励", "a:earn.badge:claim")]];
    tpl_view(ctx, "earn_badge", &[], rows).with_capability("earn.badge")
}

pub(crate) fn render_earn_bio(ctx: &BotRuntimeContext) -> PageView {
    let rows = vec![vec![me_cb("🎁 领取奖励", "a:earn.bio:claim")]];
    tpl_view(ctx, "earn_bio", &[], rows).with_capability("earn.bio")
}

pub(crate) fn render_earn_share(ctx: &BotRuntimeContext, uid: i64, back_cb: &str) -> PageView {
    let link = format!("https://t.me/{}?start=a_{}", ctx.endpoint.username, uid);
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
/// 我的 → 克隆机器人：说明 + 开始按钮（实际 Token 接收在私聊 PendingInput 中完成）。
pub(crate) fn render_me_clone_bot(ctx: &BotRuntimeContext) -> PageView {
    let rows = vec![vec![ButtonSpec::callback("🤖 开始克隆", "a:bot.clone:start")]];
    tpl_view(ctx, "me_clone_bot", &[], rows).with_capability("bot.clone")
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
        "earn_share" => Some(render_earn_share(ctx, uid, back_cb)),
        "earn_badge" => Some(render_earn_badge(ctx)),
        "earn_bio" => Some(render_earn_bio(ctx)),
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
        let token = query_token(&r.keyword);
        if ctx.engine.storage.put_query_token(&token, &r.keyword).await.is_err() {
            continue;
        }
        if let Ok(url) = Url::parse(&format!(
            "https://t.me/{}?start=q_{}",
            ctx.endpoint.username, token
        )) {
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



















