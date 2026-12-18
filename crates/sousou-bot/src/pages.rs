//! Builtin 页面渲染器：只负责把能力数据渲染成页面内容。
//! 暂时沿用 `(text, keyboard)` 旧签名，后续由 `PageView` 契约逐步替换；
//! Telegram / MiniApp / 后台编排三个适配器共享同一批能力数据。

use crate::handlers::{html_escape, truncate_chars, BotRuntimeContext, TgBot};
use crate::render::{escape_html, query_token};
use chrono::Utc;
use sousou_core::*;
use teloxide::prelude::*;
use teloxide::sugar::request::RequestLinkPreviewExt;
use teloxide::types::{ChatId, InlineKeyboardButton, InlineKeyboardMarkup, ParseMode};
use url::Url;
/// 🧭 发现领域及关键词（Miniapp 发现页左侧领域导航与 Bot「发现」共用）。
/// 发现领域的热度来源：近三天热搜池（先有搜索计数，再有领域归属）。
pub(crate) async fn discover_hot_clusters(
    ctx: &BotRuntimeContext,
) -> (Vec<sousou_core::discover::DomainCluster>, Vec<(String, i64)>) {
    let now = Utc::now();
    let (from, to) = HotWindow::ThreeDays.range(now);
    let rows = ctx
        .engine
        .storage
        .hot_keywords(from, to, 300)
        .await
        .unwrap_or_default();
    let sanitized: Vec<(String, i64)> = rows
        .into_iter()
        .filter(|(kw, _)| {
            let compact: String = kw
                .to_lowercase()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            sousou_algo::video_vertical::explicit_minor_age(&compact).is_none()
        })
        .collect();
    // 分类与运营覆盖来自后台「热搜管理」；DB 为空时退回内置编排。
    let stored = ctx.engine.storage.list_hot_categories().await.unwrap_or_default();
    // 分类完全由后台编排：删空就是没有分类，不再回退到内置列表。
    let mut domains: Vec<sousou_core::discover::DomainSpec> = Vec::new();
    let mut id_to_index: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    for c in stored.iter().filter(|c| c.enabled) {
        id_to_index.insert(c.id, domains.len());
        domains.push(sousou_core::discover::DomainSpec {
            emoji: c.emoji.clone(),
            name: c.name.clone(),
            keywords: c.keywords.clone(),
        });
    }
    let meta = ctx.engine.storage.list_hot_keyword_meta(5000).await.unwrap_or_default();
    let rules: Vec<sousou_core::discover::ClusterRule> = meta
        .iter()
        .map(|m| sousou_core::discover::ClusterRule {
            keyword: m.keyword.clone(),
            category_index: m.category_id.and_then(|id| id_to_index.get(&id).copied()),
            enabled: m.enabled,
            sort: m.sort as i64,
        })
        .collect();
    sousou_core::discover::cluster_with_rules(&sanitized, &domains, &rules, 6)
}

/// 🧭 发现首页（menu|discover）：领域来自热搜词的聚类，按热度总量排序；
/// 未归类的热搜词进入「新热词」桶。
pub(crate) async fn render_discover_categories(ctx: &BotRuntimeContext) -> (String, InlineKeyboardMarkup) {
    let (clusters, _unmatched) = discover_hot_clusters(ctx).await;
    let text = if clusters.is_empty() {
        "🧭 发现领域\n\n暂无分类，请在后台「热搜管理 → 内容分类」创建。".to_string()
    } else {
        "🧭 发现领域\n\n点击领域查看关键词：".to_string()
    };
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let mut row: Vec<InlineKeyboardButton> = Vec::new();
    for (idx, c) in clusters.iter().enumerate() {
        row.push(InlineKeyboardButton::callback(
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
    rows.push(vec![InlineKeyboardButton::callback("🔙 返回", "a:nav.start")]);
    (text, InlineKeyboardMarkup::new(rows))
}

/// 🧭 领域关键词（menu|discover|<idx> / menu|discover|new）：
/// 热搜词在前（按热度），策展词表兜底；点关键词才真正执行搜索。
pub(crate) async fn render_discover_keywords(
    ctx: &BotRuntimeContext,
    sel: Option<usize>,
) -> (String, InlineKeyboardMarkup) {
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
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let mut row: Vec<InlineKeyboardButton> = Vec::new();
    for kw in words {
        let token = query_token(&kw);
        if ctx.engine.storage.put_query_token(&token, &kw).await.is_err() {
            continue;
        }
        if let Ok(url) = Url::parse(&format!(
            "https://t.me/{}?start=q_{}",
            ctx.endpoint.username, token
        )) {
            row.push(InlineKeyboardButton::url(kw, url));
            if row.len() == 3 {
                rows.push(std::mem::take(&mut row));
            }
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    rows.push(vec![InlineKeyboardButton::callback("🔙 返回", "a:discover.categories")]);
    (text, InlineKeyboardMarkup::new(rows))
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
pub(crate) fn ordered_ranking_defs(defs: &[RankingDef]) -> Vec<RankingDef> {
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

pub(crate) async fn render_rank_overview(ctx: &BotRuntimeContext) -> (String, InlineKeyboardMarkup) {
    let defs = ordered_ranking_defs(&ctx.engine.storage.list_ranking_defs().await.unwrap_or_default());
    let mut text = String::from("<b>🏆 排行榜</b>\n按收录与运营数据定时重算；点下方按钮查看完整榜单。\n");
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    let mut btn_row: Vec<InlineKeyboardButton> = Vec::new();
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
        text.push_str(&format!(
            "\n<b>{} {}</b>\n",
            rank_board_icon(&d.key),
            escape_html(&d.title)
        ));
        if items.is_empty() {
            text.push_str("暂无达标榜单数据\n");
        } else {
            for (i, it) in items.iter().take(3).enumerate() {
                let title = rank_item_title(it);
                text.push_str(&format!(
                    "{}. {}\n",
                    i + 1,
                    escape_html(if title.is_empty() { "—" } else { title.as_str() })
                ));
            }
        }
        btn_row.push(InlineKeyboardButton::callback(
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
    rows.push(vec![InlineKeyboardButton::callback("🔙 返回", "a:nav.start")]);
    (text, InlineKeyboardMarkup::new(rows))
}

pub(crate) async fn render_rank_board(ctx: &BotRuntimeContext, key: &str) -> (String, InlineKeyboardMarkup) {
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
    let mut text = format!(
        "<b>{} {}</b>\n",
        rank_board_icon(&def.key),
        escape_html(&def.title)
    );
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    if items.is_empty() {
        text.push_str("\n暂无达标榜单数据");
    } else {
        text.push('\n');
        for (i, it) in items.iter().take(10).enumerate() {
            let title = rank_item_title(it);
            let title_disp = if title.is_empty() {
                format!("条目 {}", i + 1)
            } else {
                title.clone()
            };
            let sub = rank_item_sub(it, &def.key);
            text.push_str(&format!(
                "{}. <b>{}</b>{}\n",
                i + 1,
                escape_html(&title_disp),
                if sub.is_empty() {
                    String::new()
                } else {
                    format!("\n   <i>{}</i>", escape_html(&sub))
                }
            ));
            if i < 5 && !title.is_empty() {
                let token = query_token(&title);
                if ctx.engine.storage.put_query_token(&token, &title).await.is_ok() {
                    rows.push(vec![InlineKeyboardButton::callback(
                        format!("🔎 {}", short_button_label(&title_disp, 18)),
                        format!("s:{token}:all:all:rel:1:all:0"),
                    )]);
                }
            }
        }
    }
    rows.push(vec![
        InlineKeyboardButton::callback("🔙 返回榜单", "a:ranking.overview"),
        InlineKeyboardButton::callback("🏠 首页", "a:nav.start"),
    ]);
    (text, InlineKeyboardMarkup::new(rows))
}
// ============================================================================
// 我的 / 营销中心 / 充值 / 邀请 / 增长台 / 增长报表 / 召回提醒
// ============================================================================

pub(crate) fn me_cb(label: impl Into<String>, data: impl Into<String>) -> InlineKeyboardButton {
    InlineKeyboardButton::callback(label.into(), data.into())
}

pub(crate) fn me_url(label: impl Into<String>, raw: &str) -> InlineKeyboardButton {
    match Url::parse(raw) {
        Ok(u) => InlineKeyboardButton::url(label.into(), u),
        Err(_) => InlineKeyboardButton::callback(label.into(), "a:nav.soon:链接"),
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
) -> (String, InlineKeyboardMarkup) {
    let a = me_assets(ctx, uid).await;
    let first = a.owned.first().map(|g| g.chat_title.clone()).unwrap_or_default();
    let auto = a.groups.len();
    let assist = a.channels.len();
    let mut text = String::new();
    text.push_str("👤 <b>我的</b>\n");
    text.push_str(&format!("🆔 {} · {}\n\n", uid, html_escape(display_name)));
    text.push_str("💰 余额\n");
    text.push_str(&format!(
        "营销 {} · 联盟 {} · 邀请 0.0000\n",
        fmt_usdt4(a.wallet.ad_balance_cents),
        fmt_usdt4(a.wallet.earning_balance_cents)
    ));
    text.push_str("💸 提现：小程序提交，管理员审核。\n\n");
    text.push_str(&format!("👨‍👩‍👧 我的群 {} · 频道 {}\n", a.groups.len(), a.channels.len()));
    text.push_str(&format!("📌 待办：自动自荐 {} · 助力 {}\n", auto, assist));
    if first.is_empty() {
        text.push_str("🎯 建议先做：添加群组或频道后生成增长建议");
    } else {
        text.push_str(&format!("🎯 建议先做：为「{}」开启自荐", html_escape(&first)));
    }
    let _ = auto;
    (text, InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()))
}

pub(crate) async fn render_me_marketing(ctx: &BotRuntimeContext, uid: i64) -> (String, InlineKeyboardMarkup) {
    let a = me_assets(ctx, uid).await;
    let analytics = ctx.engine.storage.query_analytics(30, 5).await.ok();
    let mut text = String::new();
    text.push_str("📈 <b>搜搜 营销中心</b>\n\n");
    text.push_str(&format!("🪙 营销余额: {} USDT\n\n", fmt_usdt2(a.wallet.ad_balance_cents)));
    text.push_str("📊 <b>平台搜索活跃（近30天）</b>\n");
    if let Some(an) = analytics {
        text.push_str(&format!("• 总搜索：{}\n• 活跃用户：{}\n", an.total_queries, an.unique_users));
        for (bot, cnt) in an.by_bot.iter().take(6) {
            text.push_str(&format!("• @{} 搜索：{}\n", html_escape(bot), cnt));
        }
    } else {
        text.push_str("• 暂无统计数据\n");
    }
    text.push_str("\n👇 请选择广告类型");
    (text, InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()))
}

pub(crate) async fn render_me_bills(ctx: &BotRuntimeContext, uid: i64) -> (String, InlineKeyboardMarkup) {
    let orders = ctx
        .engine
        .storage
        .list_payment_orders_for_user(uid, 10)
        .await
        .unwrap_or_default();
    let mut text = String::from("📜 <b>历史账单</b>\n");
    if orders.is_empty() {
        text.push_str("\n暂无充值订单。");
    } else {
        for o in &orders {
            let st = match o.status.as_str() {
                "paid" => "已支付",
                "pending" | "created" => "待支付",
                "expired" => "已过期",
                "failed" => "失败",
                other => other,
            };
            text.push_str(&format!(
                "\n🧾 <code>{}</code>\n{} · {}\n",
                html_escape(&o.order_id),
                fmt_usdt2(o.amount_cents),
                st
            ));
        }
    }
    (text, InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()))
}

pub(crate) fn render_me_recharge(_back_cb: &str) -> (String, InlineKeyboardMarkup) {
    ("👇 请选择存款方式".to_string(), InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()))
}

pub(crate) fn render_me_usdt(ctx: &BotRuntimeContext) -> (String, InlineKeyboardMarkup) {
    let Some(pay) = &ctx.payment else {
        return (
            "⚠️ 当前实例未配置在线支付，请联系管理员手动充值。".to_string(),
            InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()),
        );
    };
    let p = pay.provider();
    let s = pay.settings();
    let text = format!(
        "💳 <b>USDT (TRC20) 充值</b>\n\n支持 {} / {}\n单笔 {} – {} USDT\n支付成功后自动到账。\n\n请选择充值金额：",
        p.token().to_uppercase(),
        p.network(),
        fmt_usdt2(s.min_cents),
        fmt_usdt2(s.max_cents)
    );
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    for cents in [1000_i64, 5000, 10000] {
        if cents >= s.min_cents && cents <= s.max_cents {
            rows.push(vec![me_cb(format!("💳 充值 {}", cents / 100), format!("a:me.recharge:{}", cents))]);
        }
    }
    rows.push(vec![me_cb("✏️ 自定义金额", "a:me.recharge:custom")]);
    (text, InlineKeyboardMarkup::new(rows))
}

pub(crate) async fn render_me_invite(
    ctx: &BotRuntimeContext,
    uid: i64,
    back_cb: &str,
) -> (String, InlineKeyboardMarkup) {
    let a = me_assets(ctx, uid).await;
    let link = format!("https://t.me/{}?start=a_{}", ctx.endpoint.username, uid);
    let share_text = "来搜搜搜索，发现更多频道与群组";
    let tg_share = format!(
        "https://t.me/share/url?url={}&text={}",
        pct_encode(&link),
        pct_encode(share_text)
    );
    let x_share = format!(
        "https://twitter.com/intent/tweet?url={}&text={}",
        pct_encode(&link),
        pct_encode(share_text)
    );
    let mut text = String::new();
    text.push_str("💌 <b>邀请好友</b>\n\n");
    text.push_str("🎁 分享奖励：每邀请 1 个有效用户，奖励 0.2024 USDT\n");
    text.push_str("🎁 二级分享奖励：好友再邀请 1 个有效用户，奖励 0.002 USDT\n");
    text.push_str("🎁 搜索奖励：好友每次使用搜索，最高奖励 0.03 USDT\n");
    text.push_str("🎁 二级搜索奖励：好友的好友搜索，奖励 0.0009 USDT\n\n");
    text.push_str("💡 奖励余额满 30 USDT 可在小程序申请提现，管理员人工审核后处理\n");
    text.push_str("🛡️ 正常收益会继续累计；异常流量会在提现审核时复核\n");
    text.push_str("⚠️ 虚假用户/刷量会被封禁并取消违规收益\n\n");
    text.push_str("💰 奖励余额: 0.0000\n");
    text.push_str("💰 预计今日搜索收益: 0（次日发放到奖励余额）\n");
    text.push_str(&format!("👛 群主收益余额: {}\n\n", fmt_usdt4(a.wallet.earning_balance_cents)));
    text.push_str("🔗 邀请链接（点击复制）：\n");
    text.push_str(&format!("<code>{}</code>", html_escape(&link)));
    let _ = back_cb;
    let rows = vec![
        vec![me_url("📨 电报分享 ↗", &tg_share), me_url("𝕏 分享到 X ↗", &x_share)],
    ];
    (text, InlineKeyboardMarkup::new(rows))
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

pub(crate) async fn growth_is_indexed(ctx: &BotRuntimeContext, g: &GroupSettings) -> bool {
    if let Some(u) = g.chat_username.as_deref() {
        if let Ok(Some(p)) = ctx.engine.storage.find_peer_by_username(u).await {
            return p.status == "active";
        }
    }
    false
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

pub(crate) async fn growth_snapshot(ctx: &BotRuntimeContext, a: &MeAssets) -> GrowthSnapshot {
    let mut snap = GrowthSnapshot {
        indexed: 0,
        self_on: 0,
        mutual_on: 0,
        self_off_first: None,
        self_off_first_id: None,
        recall: Vec::new(),
        self_sent: 0,
        self_score: 0.0,
        mutual_sent: 0,
        mutual_click: 0,
        similar_out: 0,
        similar_in: 0,
        assist: 0,
        share_search: 0,
        shareable: 0,
    };
    for g in &a.owned {
        let st = growth_state(ctx, g.chat_id).await;
        let self_on = st.get("self_recommend").and_then(|v| v.as_bool()).unwrap_or(false);
        let mutual_on = st.get("mutual_push").and_then(|v| v.as_bool()).unwrap_or(false);
        let indexed = growth_is_indexed(ctx, g).await;
        if indexed {
            snap.indexed += 1;
        }
        if self_on {
            snap.self_on += 1;
        }
        if mutual_on {
            snap.mutual_on += 1;
        }
        if g.chat_username.is_some() {
            snap.shareable += 1;
        }
        snap.self_sent += st.get("self_sent").and_then(|v| v.as_i64()).unwrap_or(0);
        snap.self_score += st.get("self_score").and_then(|v| v.as_f64()).unwrap_or(0.0);
        snap.mutual_sent += st.get("mutual_sent").and_then(|v| v.as_i64()).unwrap_or(0);
        snap.mutual_click += st.get("mutual_click").and_then(|v| v.as_i64()).unwrap_or(0);
        snap.similar_out += st.get("similar_out").and_then(|v| v.as_i64()).unwrap_or(0);
        snap.similar_in += st.get("similar_in").and_then(|v| v.as_i64()).unwrap_or(0);
        snap.assist += st.get("assist").and_then(|v| v.as_i64()).unwrap_or(0);
        snap.share_search += st.get("share_search").and_then(|v| v.as_i64()).unwrap_or(0);
        let is_channel = g.chat_type.eq_ignore_ascii_case("channel");
        if !self_on && snap.self_off_first.is_none() {
            snap.self_off_first = Some(g.chat_title.clone());
            snap.self_off_first_id = Some(g.chat_id);
        }
        if !indexed {
            let reason = if is_channel {
                "频道待申请收录".to_string()
            } else {
                "群组收录人数待核验 · 满 50 人可申请收录".to_string()
            };
            snap.recall.push((g.chat_id, g.chat_title.clone(), reason, if is_channel { "channel" } else { "group" }));
        } else if !self_on {
            snap.recall.push((g.chat_id, g.chat_title.clone(), "可开启自动自荐，先补基础曝光".to_string(), if is_channel { "channel" } else { "group" }));
        } else if !mutual_on {
            snap.recall.push((g.chat_id, g.chat_title.clone(), "可开启互推，交换真实访客".to_string(), if is_channel { "channel" } else { "group" }));
        }
    }
    snap
}

pub(crate) async fn render_me_growth(ctx: &BotRuntimeContext, uid: i64) -> (String, InlineKeyboardMarkup) {
    let a = me_assets(ctx, uid).await;
    let snap = growth_snapshot(ctx, &a).await;
    let auto = a.owned.len().saturating_sub(snap.self_on);
    let first_off = snap.self_off_first.clone().unwrap_or_default();
    let first_html = html_escape(&first_off);
    let mut text = String::new();
    text.push_str("🚀 <b>搜搜增长台</b>\n");
    text.push_str("把搜索曝光、免费增长、付费放大和商业承接放在一个地方。\n\n");
    text.push_str("📊 <b>经营总览</b>\n");
    text.push_str(&format!("管理资产：群组 {} · 频道 {}\n", a.groups.len(), a.channels.len()));
    text.push_str(&format!(
        "搜索流量：近7天曝光 0（群频道 0 · 频道内容 0）\n"
    ));
    text.push_str(&format!(
        "增长结果：相似推荐获得 {} 次点击 · 互推点击 {}\n",
        snap.similar_in, snap.mutual_click
    ));
    text.push_str(&format!(
        "增长动作：自动自荐 {} 次（默认每 1 天 1 次） · 互推 {} 次 · 助力 {}\n\n",
        snap.self_on, snap.mutual_on, snap.assist
    ));
    text.push_str("🩺 <b>经营诊断</b>\n");
    text.push_str(&format!("待提交收录：{}\n", a.owned.len().saturating_sub(snap.indexed)));
    text.push_str("待开通内容收录：0\n");
    text.push_str(&format!("可开启自动自荐：{}\n", auto));
    text.push_str(&format!("可开启 搜搜互推：{}\n", a.owned.len().saturating_sub(snap.mutual_on)));
    text.push_str(&format!("可分享助力链接：{}\n", snap.shareable));
    text.push_str(&format!("待召回对象：{}\n", snap.recall.len()));
    if !first_off.is_empty() {
        text.push_str(&format!("例如：{}\n", first_html));
    }
    text.push('\n');
    if auto > 0 {
        text.push_str(&format!("下一步：有 {} 个 chat 可以开启自动自荐，先补基础曝光。\n", auto));
        if !first_off.is_empty() {
            text.push_str("\n🎯 <b>优先推进对象</b>\n");
            text.push_str(&format!("1. 自动自荐 · {}\n", first_html));
            text.push_str(&format!("2. 助力分享 · {}\n", first_html));
            text.push_str(&format!("\n已定位到「{}」，点击首个高亮按钮可直接处理。", first_html));
        }
    } else if a.owned.is_empty() {
        text.push_str("下一步：添加群组或频道后，再开启自动自荐补充曝光。");
    } else {
        text.push_str("下一步：当前没有待处理事项，保持运营节奏即可。");
    }
    let action_label = if first_off.is_empty() {
        if snap.self_on > 0 { "📣 关闭自动自荐".to_string() } else { "📣 开启自动自荐".to_string() }
    } else {
        format!("📣 为「{}」开启自荐", first_off)
    };
    let rows = vec![vec![me_cb(action_label, "a:growth.auto_self:toggle")]];
    (text, InlineKeyboardMarkup::new(rows))
}

pub(crate) async fn render_me_report(ctx: &BotRuntimeContext, uid: i64) -> (String, InlineKeyboardMarkup) {
    let a = me_assets(ctx, uid).await;
    let snap = growth_snapshot(ctx, &a).await;
    let weekly_on = weekly_report_enabled(ctx, uid).await;
    let mut text = String::new();
    text.push_str("📈 <b>增长报表</b>\n");
    text.push_str(&format!("👥 群组资产：{}\n", a.groups.len()));
    text.push_str(&format!("📣 频道资产：{}\n", a.channels.len()));
    text.push_str("🟢 已开通内容收录频道：0\n");
    text.push_str(&format!(
        "🟢 已开启自动自荐：{}（群组 {} / 频道 {}）\n",
        snap.self_on,
        a.groups.len().min(snap.self_on),
        snap.self_on.saturating_sub(a.groups.len())
    ));
    text.push_str(&format!("🤝 已开启 搜搜互推：{}\n\n", snap.mutual_on));
    text.push_str("📊 <b>累计数据</b>\n");
    text.push_str(&format!(
        "自荐累计发送：{}\n自荐累计加分：{:.3}\n互推累计发送：{}\n互推去重点击：{}\n",
        snap.self_sent, snap.self_score, snap.mutual_sent, snap.mutual_click
    ));
    text.push_str(&format!(
        "相似推荐带出点击：{}\n相似推荐获得点击：{}\n助力累计：{}\n搜索分享带来搜索：{}\n",
        snap.similar_out, snap.similar_in, snap.assist, snap.share_search
    ));
    text.push_str(&format!("待召回对象：{}\n", snap.recall.len()));
    text.push_str("群运营周报：每周一，仅发群主\n\n");
    text.push_str("📊 <b>近7天趋势</b>\n");
    text.push_str("自动自荐：近7天 0 · 持平\n互推发送：近7天 0 · 持平\n互推点击：近7天 0 · 持平\n");
    text.push_str("相似带出：近7天 0 · 持平\n相似获得：近7天 0 · 持平\n助力：近7天 0 · 持平\n搜索分享：近7天 0 · 持平\n\n");
    if !snap.recall.is_empty() {
        text.push_str(&format!("📌 当前优先：有 {} 个 chat 待处理，先补基础曝光。\n\n", snap.recall.len()));
    } else {
        text.push_str("📌 当前优先：暂无待处理项。\n\n");
    }
    text.push_str("🏆 <b>当前带量前三</b>\n");
    if a.owned.is_empty() {
        text.push_str("暂无数据");
    } else {
        for (i, g) in a.owned.iter().take(3).enumerate() {
            text.push_str(&format!(
                "{}. {} · 互推 {} / 相似带出 {} / 相似获得 {} / 助力 {}\n",
                i + 1,
                html_escape(&g.chat_title),
                snap.mutual_on,
                snap.similar_out,
                snap.similar_in,
                snap.assist
            ));
        }
    }
    let weekly_label = if weekly_on { "🔕 关闭群周报" } else { "🔔 开启群周报" };
    let rows = vec![vec![me_cb(weekly_label, "a:me.report:weekly")]];
    (text, InlineKeyboardMarkup::new(rows))
}

pub(crate) async fn render_me_recall(ctx: &BotRuntimeContext, uid: i64) -> (String, InlineKeyboardMarkup) {
    let a = me_assets(ctx, uid).await;
    let snap = growth_snapshot(ctx, &a).await;
    let mut text = String::new();
    text.push_str("🔔 <b>召回提醒</b>\n\n");
    text.push_str(&format!("待召回对象: {}\n\n优先处理\n", snap.recall.len()));
    if snap.recall.is_empty() {
        text.push_str("暂无待召回对象。");
    } else {
        for (i, (_id, title, reason, kind)) in snap.recall.iter().enumerate() {
            let icon = if *kind == "channel" { "📣" } else { "👥" };
            text.push_str(&format!(
                "{}. {} {} · {}\n   ↳ {}。\n",
                i + 1,
                icon,
                html_escape(title),
                if *kind == "channel" { "频道" } else { "群组" },
                html_escape(reason)
            ));
        }
    }
    let mut rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    for (i, (_id, title, _reason, kind)) in snap.recall.iter().take(6).enumerate() {
        rows.push(vec![me_cb(
            format!("{}. {}", i + 1, title),
            format!("a:me.assets:{}", kind),
        )]);
    }
    (text, InlineKeyboardMarkup::new(rows))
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
        lower.contains("搜搜") || lower.contains("sousou")
    } else {
        let bio = chat.bio().unwrap_or("");
        let lower = bio.to_lowercase();
        lower.contains("t.me/") || lower.contains("搜搜") || lower.contains("sousou")
    };
    if !eligible {
        return if kind == "badge" {
            "暂未满足领取条件：请先把昵称加入「搜搜」后再领取。".to_string()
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
) -> (String, InlineKeyboardMarkup) {
    let a = me_assets(ctx, uid).await;
    let is_channel = kind == "channel";
    let list = if is_channel { &a.channels } else { &a.groups };
    let mut text = if is_channel {
        String::from("📣 <b>频道管理</b>\n")
    } else {
        String::from("👥 <b>群组管理</b>\n")
    };
    if is_channel {
        text.push_str(&format!(
            "\n💰 待提现\n≈ {} USDT\n💡 提示：余额 >= 30 U 将在每月 5 日前自动提取到 Okpay 钱包。\n",
            fmt_usdt4(a.wallet.earning_balance_cents)
        ));
        text.push_str("\n👇 以下是您的频道列表\n添加时请核对目标频道名；授权后会显示收录与增长条件。\n");
    } else {
        text.push_str("\n👇 以下是您的群组列表\n添加时请核对目标群名；授权后可查看收录条件，按需配置群管。\n");
    }
    text.push_str(&format!("\n共 {} 个\n", list.len()));
    for g in list.iter().take(20) {
        let uname = g
            .chat_username
            .as_deref()
            .map(|u| format!(" (@{})", u))
            .unwrap_or_default();
        text.push_str(&format!("\n• {}{}", html_escape(&g.chat_title), html_escape(&uname)));
    }
    if list.is_empty() {
        text.push_str("\n还没有管理中的群组或频道。");
    }
    (text, InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()))
}


// ---------------------------------------------------------------------------
// 帮助中心（menu|help）
// ---------------------------------------------------------------------------

pub(crate) async fn render_help_home(ctx: &BotRuntimeContext) -> (String, InlineKeyboardMarkup) {
    let mut text = String::new();
    text.push_str("❓ <b>搜搜 使用帮助</b>\n\n");
    text.push_str("💡 最快的用法：直接给我发送一个关键词，立即搜索群组、频道、视频。\n\n");
    text.push_str("搜搜 也是群主和频道主的增长工具。选择你现在要做的事：\n\n");
    text.push_str("🔍 找资源：搜索群组、频道、视频、音乐和帖子\n");
    text.push_str("📥 收录群/频道：进入 搜搜 搜索流量池，让更多用户能找到你\n");
    text.push_str("🛡 管理群/频道：反垃圾、验证、统计与运营\n");
    text.push_str("📈 增长与曝光：查看曝光、使用自荐、互推和助力\n");
    text.push_str("💲 营销与赚钱：购买流量或参与推广收益\n\n");
    text.push_str(&format!(
        "认准 搜搜 永久用户名：@{}",
        html_escape(&ctx.endpoint.username)
    ));
    (text, InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()))
}

pub(crate) fn render_help_search(ctx: &BotRuntimeContext) -> (String, InlineKeyboardMarkup) {
    let bot = html_escape(&ctx.endpoint.username);
    let mut text = String::new();
    text.push_str("🔍 <b>怎么使用 搜搜 搜索</b>\n\n");
    text.push_str("私聊搜索\n");
    text.push_str("直接发送关键词，例如 电影、音乐、AI工具。结果支持群组、频道、视频、图片、音乐和帖子筛选。\n\n");
    text.push_str("在任意聊天中搜索\n");
    text.push_str(&format!("输入 @{} 关键词，从结果中点选并发送。\n\n", bot));
    text.push_str("在群聊里搜索\n");
    text.push_str("发送 /s 关键词 或 /so 关键词。群主开启群内搜索后，也可以直接发送普通关键词。\n\n");
    text.push_str("查群/频道状态\n");
    text.push_str("把公开链接或 @用户名 直接发给 搜搜，即可查看收录、权重、曝光和相似推荐。");
    (text, InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()))
}

pub(crate) fn render_help_index(ctx: &BotRuntimeContext) -> (String, InlineKeyboardMarkup) {
    let mut text = String::new();
    text.push_str("📕 <b>怎么收录群组或频道</b>\n\n");
    text.push_str("1. 群组或频道需要有可公开访问的链接\n");
    text.push_str("2. 把 搜搜 添加为管理员，让资料和内容保持更新\n");
    text.push_str("3. 打开「群组管理」或「频道管理」检查状态\n");
    text.push_str("4. 满足条件后点击「提交收录」，通过审核即可进入公开搜索\n\n");
    text.push_str("频道还可以申请内容收录，让具体帖子、视频和图片直接获得搜索曝光。\n\n");
    text.push_str("💡 直接把群/频道链接发给 搜搜，也能立即查看当前缺少哪一步。");
    let _ = &ctx.endpoint.username;
    (text, InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()))
}

pub(crate) fn render_help_admin() -> (String, InlineKeyboardMarkup) {
    let mut text = String::new();
    text.push_str("🛡 <b>群组与频道管理</b>\n\n");
    text.push_str("群组\n");
    text.push_str("反广告、入群验证、欢迎消息、新成员限制、警告/禁言/踢出、签到、红包、抽奖、群统计和群内搜索。\n\n");
    text.push_str("频道\n");
    text.push_str("收录状态、内容收录、定时发帖、自动按钮、互推、自荐、助力、曝光与转化数据。\n\n");
    text.push_str("管理员常用命令\n");
    text.push_str("/config 打开群设置 · 收益在「我的」菜单查看\n");
    text.push_str("/submit 提交收录（需机器人管理员）· /report 举报违规\n\n");
    text.push_str("💡 管理命令需要在群内使用；处罚类命令请回复目标消息。");
    (text, InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()))
}

pub(crate) fn render_help_growth() -> (String, InlineKeyboardMarkup) {
    let mut text = String::new();
    text.push_str("📈 <b>增长与曝光</b>\n\n");
    text.push_str("搜搜 把群主和频道主的增长动作集中在「搜搜增长台」：\n\n");
    text.push_str("📊 真实曝光：查看今日、昨日及近 7/30 天的群频道卡片曝光和频道内容曝光\n");
    text.push_str("🎖 搜搜 权重：公开显示 0-10 评级，值越高代表综合评级越高；具体公式不公开\n");
    text.push_str("🔁 自动自荐：持续补充免费公开曝光\n");
    text.push_str("🤝 搜搜互推：和同类群频道交换真实访客\n");
    text.push_str("⚡ 助力：邀请用户帮助目标获得更多曝光\n");
    text.push_str("💲 营销中心：用关键词/广告等产品放大流量\n\n");
    text.push_str("💡 先完成收录，再在增长台处理系统给出的唯一下一步。");
    (text, InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()))
}

pub(crate) fn render_help_commands() -> (String, InlineKeyboardMarkup) {
    let mut text = String::new();
    text.push_str("⌨️ <b>搜搜 常用命令</b>\n\n");
    text.push_str("私聊\n");
    text.push_str("/start 首页 · /help 使用帮助\n");
    text.push_str("/hotkeys 热搜 · /rank 群频道榜\n");
    text.push_str("/invite 邀请好友 · /submit 提交群组或频道收录\n");
    text.push_str("/report 举报违规内容 · /recharge 充值\n");
    text.push_str("钱包、提现、广告与增长：打开「我的」菜单\n\n");
    text.push_str("群管理员\n");
    text.push_str("/config 打开群设置\n");
    text.push_str("/cancel 取消当前输入\n\n");
    text.push_str("💡 群内管理命令需要机器人具备管理员权限。");
    (text, InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()))
}

pub(crate) fn render_help_announce() -> (String, InlineKeyboardMarkup) {
    let mut text = String::new();
    text.push_str("📰 <b>官方公告</b>\n\n");
    text.push_str("• 搜搜 搜索与收录持续开放，提交后进入审核队列。\n");
    text.push_str("• 群主收益按日结算，满额可在小程序申请提现，管理员人工复核。\n");
    text.push_str("• 官方防失联导航频道：@sousou_cn\n");
    text.push_str("• 专享备用号：@sousou_vip_bot\n");
    (text, InlineKeyboardMarkup::new(Vec::<Vec<InlineKeyboardButton>>::new()))
}

// ---------------------------------------------------------------------------
// 赚钱（menu|earn）：奖励总览 + 个人简介 / 昵称奖励
// ---------------------------------------------------------------------------

pub(crate) async fn render_earn_home(ctx: &BotRuntimeContext, uid: i64) -> (String, InlineKeyboardMarkup) {
    let link = format!("https://t.me/{}?start=a_{}", ctx.endpoint.username, uid);
    let share_text = "来搜搜搜索，发现更多频道与群组";
    let tg_share = format!(
        "https://t.me/share/url?url={}&text={}",
        pct_encode(&link),
        pct_encode(share_text)
    );
    let mut text = String::new();
    text.push_str("🎁 <b>来 搜搜 一起赚奖励</b>\n\n");
    text.push_str("1) 邀请好友：每邀请 1 位有效好友 +0.2024 USDT，好友产生有效搜索后可获得持续奖励\n");
    text.push_str("2) 新手推广奖励：简介挂个人邀请链接，昵称含 搜搜，首次各 +0.5 USDT，参与期间每项每天最多领取一次\n");
    text.push_str("3) 关注官方频道：新手奖励 +0.3 USDT，之后每日可领随机奖励\n\n");
    text.push_str("邀请链接：\n");
    text.push_str(&format!("<code>{}</code>", html_escape(&link)));
    let _ = &ctx.endpoint.username;
    let rows = vec![vec![me_url("🎁 一键分享赚 USDT ↗", &tg_share)]];
    (text, InlineKeyboardMarkup::new(rows))
}

pub(crate) fn render_earn_badge() -> (String, InlineKeyboardMarkup) {
    let mut text = String::new();
    text.push_str("🏷 <b>昵称新手推广奖励</b>\n\n");
    text.push_str("将 搜搜 加入昵称，即可领取奖励。\n");
    text.push_str("首次领取 0.5 USDT，后续随机 0.01 ~ 0.05 USDT。参与期间每天最多领取一次。\n\n");
    text.push_str("轻触复制\n");
    text.push_str("<code>搜搜</code>");
    let rows = vec![vec![me_cb("🎁 领取奖励", "a:earn.badge:claim")]];
    (text, InlineKeyboardMarkup::new(rows))
}

pub(crate) fn render_earn_bio() -> (String, InlineKeyboardMarkup) {
    let mut text = String::new();
    text.push_str("🏅 <b>个人简介推广奖励</b>\n\n");
    text.push_str("把个人邀请链接挂到 Telegram 简介，即可领取奖励。\n");
    text.push_str("首次领取 0.5 USDT，后续随机 0.01 ~ 0.05 USDT。参与期间每天最多领取一次。\n\n");
    text.push_str("轻触复制\n");
    text.push_str("<code>来搜搜搜索，发现更多频道与群组</code>");
    let rows = vec![vec![me_cb("🎁 领取奖励", "a:earn.bio:claim")]];
    (text, InlineKeyboardMarkup::new(rows))
}

pub(crate) fn render_earn_share(ctx: &BotRuntimeContext, uid: i64, back_cb: &str) -> (String, InlineKeyboardMarkup) {
    let link = format!("https://t.me/{}?start=a_{}", ctx.endpoint.username, uid);
    let share_text = "来搜搜搜索，发现更多频道与群组";
    let tg_share = format!(
        "https://t.me/share/url?url={}&text={}",
        pct_encode(&link),
        pct_encode(share_text)
    );
    let text = format!(
        "🎁 <b>一键分享赚 USDT</b>\n\n把邀请链接分享给好友，好友使用搜搜搜索即可获得奖励。\n\n邀请链接：\n<code>{}</code>",
        html_escape(&link)
    );
    let _ = back_cb;
    let rows = vec![vec![me_url("🎁 一键分享赚 USDT ↗", &tg_share)]];
    (text, InlineKeyboardMarkup::new(rows))
}

/// 内置动态页面渲染器（文本 + 默认键盘）；由 menu_items 的 kind=builtin 节点引用。
pub(crate) async fn render_builtin_page(
    ctx: &BotRuntimeContext,
    uid: i64,
    display_name: &str,
    page: &str,
    back_cb: &str,
) -> Option<(String, InlineKeyboardMarkup)> {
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
        "help" => Some(render_help_home(ctx).await),
        "help_search" => Some(render_help_search(ctx)),
        "help_index" => Some(render_help_index(ctx)),
        "help_admin" => Some(render_help_admin()),
        "help_growth" => Some(render_help_growth()),
        "help_commands" => Some(render_help_commands()),
        "help_announce" => Some(render_help_announce()),
        "earn" => Some(render_earn_home(ctx, uid).await),
        "earn_share" => Some(render_earn_share(ctx, uid, back_cb)),
        "earn_badge" => Some(render_earn_badge()),
        "earn_bio" => Some(render_earn_bio()),
        _ => None,
    }
}


/// 🔥 热搜（menu|hot）：展示当前时间窗的热搜词 + 5 个时间窗筛选按钮
/// （今天 / 近三天 / 近七天 / 近一月 / 近三月，默认近三天）。
/// 关键词按钮走 /start q_<token> 深链，点一下直接发起搜索。
pub(crate) async fn render_hot_page(
    ctx: &BotRuntimeContext,
    window: HotWindow,
) -> (String, InlineKeyboardMarkup) {
    let now = Utc::now();
    let (from, to) = window.range(now);
    let rows = ctx
        .engine
        .storage
        .hot_keywords(from, to, 300)
        .await
        .unwrap_or_default();
    // 自然热度 + 后台人工顺序，与管理后台 / MiniApp 共用同一套规则。
    let meta = ctx.engine.storage.list_hot_keyword_meta(5000).await.unwrap_or_default();
    let rows = sousou_core::hot::merge_hot_keywords(rows, &meta, false);
    let (pfrom, pto) = window.previous_range(now);
    let previous = ctx
        .engine
        .storage
        .hot_keywords(pfrom, pto, 200)
        .await
        .unwrap_or_default();
    let mut hot = compute_hot_trends(rows, &previous);
    hot.truncate(10);

    let mut text = format!("🔥 热搜榜 · {}\n", window.label());
    if hot.is_empty() {
        let fallback = ctx.engine.storage.list_keywords(10).await.unwrap_or_default();
        if fallback.is_empty() {
            text.push_str("\n该时间窗暂无搜索记录。\n直接发送关键词即可搜索。");
        } else {
            text.push_str("\n暂无搜索记录，先看看运营配置热词：\n");
            for (i, k) in fallback.iter().enumerate() {
                text.push_str(&format!("{}. {} · {}次\n", i + 1, k.title, k.sea));
            }
        }
    } else {
        text.push('\n');
        for (i, r) in hot.iter().enumerate() {
            let mark = match r.trend.as_deref() {
                Some("new") => " 🆕",
                Some("up") => " ↑",
                Some("hot") => " 🔥",
                _ => "",
            };
            text.push_str(&format!("{}. {} · {}次{}\n", i + 1, r.keyword, r.count, mark));
        }
    }

    let mut kb_rows: Vec<Vec<InlineKeyboardButton>> = Vec::new();
    kb_rows.push(
        HotWindow::ALL
            .iter()
            .map(|w| {
                let label = if *w == window {
                    format!("{}✓", w.label())
                } else {
                    w.label().to_string()
                };
                InlineKeyboardButton::callback(label, format!("a:hot.window:{}", w.code()))
            })
            .collect(),
    );
    let mut kw_row: Vec<InlineKeyboardButton> = Vec::new();
    for (i, r) in hot.iter().enumerate() {
        let token = query_token(&r.keyword);
        if ctx.engine.storage.put_query_token(&token, &r.keyword).await.is_err() {
            continue;
        }
        if let Ok(url) = Url::parse(&format!(
            "https://t.me/{}?start=q_{}",
            ctx.endpoint.username, token
        )) {
            kw_row.push(InlineKeyboardButton::url(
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
    kb_rows.push(vec![InlineKeyboardButton::callback("🔙 返回菜单", "a:nav.start")]);
    (text, InlineKeyboardMarkup::new(kb_rows))
}









