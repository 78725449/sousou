//! 广告域结果视图（关键词排名、订单充值、广告下单等 PageView）。

use sousou_core::view::{ButtonSpec, PageView};
use sousou_core::*;
use chrono::Utc;

use crate::view_support::{html_escape, truncate_chars};
use crate::view_support::query_token;
use crate::view_support::{fmt_usdt2, view};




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
    let offset = sousou_core::earning::beijing_tz();
    dt.with_timezone(&offset).format("%Y-%m-%d %H:%M:%S").to_string()
}

/// 关键词按钮令牌：action 层用 `store_keyword_tokens` 预先写好 `query_tokens`，
/// 视图层只消费结果（视图层不读 storage，见 §4.7）。
pub(crate) struct KeywordButtonTokens {
    /// `board.keyword` 对应的令牌。
    pub(crate) keyword: Option<String>,
    /// `board.related` 每个词对应的令牌（顺序与 `related` 一致）。
    pub(crate) related: Vec<Option<String>>,
}

/// action 层调用：为主关键词与同分类热搜词逐个写入 `query_tokens`。
pub(crate) async fn store_keyword_tokens(
    storage: &dyn StorageRepository,
    board: &KeywordRankBoard,
) -> KeywordButtonTokens {
    let mut keyword_token = None;
    let token = query_token(&board.keyword);
    if storage.put_query_token(&token, &board.keyword).await.is_ok() {
        keyword_token = Some(token);
    }
    let mut related = Vec::with_capacity(board.related.len());
    for (kw, _) in &board.related {
        let token = query_token(kw);
        let ok = storage.put_query_token(&token, kw).await.is_ok();
        related.push(if ok { Some(token) } else { None });
    }
    KeywordButtonTokens { keyword: keyword_token, related }
}

fn keyword_rank_unavailable_view(message: &str) -> PageView {
    view(message.to_string(), vec![])
}

/// `/key 关键词`：名次库存 + 实际搜索次数 + 购买/到期提醒入口。
///
/// 纯呈现：`slot` / `board` / `tokens` 由 action 层查好传入
/// （视图层不读 storage，见 docs/backend-layering-contract.md §4.7）。
pub(crate) fn keyword_rank_result_view(
    keyword: &str,
    slot: Option<&AdSlot>,
    board: std::result::Result<KeywordRankBoard, String>,
    tokens: &KeywordButtonTokens,
) -> PageView {
    let keyword = keyword.trim();
    if keyword.is_empty() {
        return keyword_rank_unavailable_view("请发送 /key 关键词 查询价格。");
    }
    let Some(slot) = slot else {
        return keyword_rank_unavailable_view("关键词排名广告暂未配置。");
    };
    if !slot.enabled {
        return keyword_rank_unavailable_view("关键词排名广告暂未开放，请稍后再试。");
    }
    let board = match board {
        Ok(b) => b,
        Err(e) => {
            return keyword_rank_unavailable_view(&format!("查询失败：{}", html_escape(&e)));
        }
    };
    let Some(token) = tokens.keyword.clone() else {
        return keyword_rank_unavailable_view("暂时无法生成关键词按钮，请稍后重试。");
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
        let rank_str = entry.rank.to_string();
        let btn = if !entry.occupied {
            ButtonSpec::callback(
                format!("{} 立即购买", rank_emoji(entry.rank)),
                format!("a:ads.keyword.quote:keyword_token={token}:rank={rank_str}"),
            )
        } else if entry.pending_review {
            ButtonSpec::callback(
                format!("{} 待审核", rank_emoji(entry.rank)),
                format!("a:ads.keyword.view:keyword_token={token}"),
            )
        } else if entry.expires_at.is_some() {
            if entry.reminder_subscribed {
                ButtonSpec::callback(
                    format!("{} 取消提醒", rank_emoji(entry.rank)),
                    format!("a:ads.keyword.reminder.set:keyword_token={token}:rank={rank_str}:enabled=false"),
                )
            } else {
                ButtonSpec::callback(
                    format!("{} 到期提醒", rank_emoji(entry.rank)),
                    format!("a:ads.keyword.reminder.set:keyword_token={token}:rank={rank_str}:enabled=true"),
                )
            }
        } else {
            ButtonSpec::callback(
                format!("{} 已售", rank_emoji(entry.rank)),
                format!("a:ads.keyword.view:keyword_token={token}"),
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
    for (idx, (kw, n)) in board.related.iter().enumerate() {
        if let Some(rel_token) = tokens.related.get(idx).cloned().flatten() {
            rel_row.push(ButtonSpec::callback(
                format!("{} · {}次", truncate_chars(kw, 14), n),
                format!("a:ads.keyword.view:keyword_token={rel_token}"),
            ));
            if rel_row.len() == 2 {
                rows.push(std::mem::take(&mut rel_row));
            }
        }
    }
    if !rel_row.is_empty() {
        rows.push(rel_row);
    }
    view(text, rows)
}

/// 立即购买名次后的 24h 锁价确认页（复用统一订单确认页完成支付）。
///
/// 纯呈现：`order` 由 action 层查好传入（视图层不读 storage，见 §4.7）。
pub(crate) fn keyword_rank_quote_view(order: AdOrder) -> PageView {
    let rank = order.rank_position.unwrap_or(0);
    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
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
            rows.push(vec![ButtonSpec::callback(
                "✅ 确认支付",
                format!("a:ads.order.view:order_id={}", order.id),
            )]);
        }
        view(text, rows)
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
            format!("a:ads.order.view:order_id={}", order.id),
        )]);
        view(text, rows)
    }
}

/// 已售名次的到期提醒订阅/取消结果页。
///
/// 纯呈现：`slot` / `board` / `tokens` 由 action 层查好传入（视图层不读 storage，见 §4.7）。
pub(crate) fn keyword_rank_reminder_view(
    _keyword: &str,
    slot: Option<&AdSlot>,
    board: std::result::Result<KeywordRankBoard, String>,
    tokens: &KeywordButtonTokens,
    rank: i32,
    subscribed: bool,
) -> PageView {
    let Some(_slot) = slot else {
        return keyword_rank_unavailable_view("关键词排名广告暂未配置。");
    };
    let board = match board {
        Ok(b) => b,
        Err(e) => {
            return keyword_rank_unavailable_view(&format!("查询失败：{}", html_escape(&e)));
        }
    };
    let Some(token) = tokens.keyword.clone() else {
        return keyword_rank_unavailable_view("暂时无法生成关键词按钮，请稍后重试。");
    };
    let Some(entry) = board.ranks.iter().find(|r| r.rank == rank) else {
        return keyword_rank_unavailable_view("名次无效。");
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
            format!("a:ads.keyword.reminder.set:keyword_token={token}:rank={}:enabled=false", rank),
        )
    } else {
        ButtonSpec::callback(
            "订阅到期提醒",
            format!("a:ads.keyword.reminder.set:keyword_token={token}:rank={}:enabled=true", rank),
        )
    };
    let rows = vec![
        vec![toggle],
        vec![ButtonSpec::callback(
            "查看全部名次和价格",
            format!("a:ads.keyword.view:keyword_token={token}"),
        )],
    ];
    view(text, rows)
}

pub(crate) fn ad_order_recharge_view(order_id: i64) -> PageView {
    let rows = vec![
        vec![ButtonSpec::callback(
            "⚪ USDT (TRC20)",
            format!("a:ads.order.recharge:order_id={order_id}"),
        )],
        vec![ButtonSpec::callback(
            "💰 Okpay 付款",
            format!("a:ads.order.recharge:order_id={order_id}"),
        )],
        vec![ButtonSpec::callback(
            "↩️ 返回订单",
            format!("a:ads.order.view:order_id={order_id}"),
        )],
    ];
    view("💳 充值

请选择充值金额：".to_string(), rows)
}

/// 统一广告订单确认页：订单号 / 类型 / 价格 / 说明 / 营销余额 + 余额感知按钮。
/// 待支付且余额充足 → 立即支付；余额不足 → 立即充值（充值后返回本页刷新）。
///
/// 纯呈现：`order` 与 `ad_balance_cents` 由 action 层查好传入，
/// 视图层不再触碰 `ctx.engine().storage`（见 docs/backend-layering-contract.md §4.7）。
pub(crate) fn ad_order_view(
    order: AdOrder,
    ad_balance_cents: i64,
) -> Option<PageView> {
    if order.owner_tg_uid <= 0 { return None; }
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
        fmt_usdt2(ad_balance_cents),
    ));

    let mut rows: Vec<Vec<ButtonSpec>> = Vec::new();
    if order.status == AD_ORDER_PENDING_PAYMENT {
        let shortfall = (order.price_cents - ad_balance_cents).max(0);
        if shortfall > 0 {
            text.push_str(&format!(
                "\n当前状态：待支付\n余额不足，还差 <code>{} USDT</code>。充值完成后返回本页即可支付。",
                fmt_usdt2(shortfall)
            ));
            rows.push(vec![ButtonSpec::callback(
                "💳 立即充值",
                format!("a:ads.order.recharge:order_id={}", order.id),
            )]);
        } else {
            text.push_str("\n当前状态：待支付\n余额充足，点击「立即支付」完成扣款并提交审核。");
            rows.push(vec![ButtonSpec::callback(
                format!("✅ 立即支付 {} USDT", fmt_usdt2(order.price_cents)),
                format!("a:ads.order.pay:order_id={}", order.id),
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
            format!("a:ads.order.edit_creative:order_id={}", order.id),
        )]);
    }
    rows.push(vec![
        ButtonSpec::callback("🔄 刷新", format!("a:ads.order.view:order_id={}", order.id)),
    ]);
    Some(view(text, rows))
}

// ── 动作：关键词排名广告（ads.keyword）与广告中心（ads.center）───────────────
