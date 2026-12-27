//! 群组配置结果视图（群组设置页）。

use sousou_core::view::{ButtonSpec, PageView};
use sousou_core::GroupSettings;

use crate::context::CapabilityContext;
use crate::view_support::html_escape;
use crate::view_support::view;



/// 群管面板：Bot `/config` 与回调刷新共用，写入与 MiniApp 增长页同一份 `group_settings`。
pub(crate) fn render_group_config_page(ctx: &dyn CapabilityContext, gs: &GroupSettings) -> PageView {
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
    text.push_str(&format!("• 自动清理：<code>{} 秒</code>\n", gs.auto_delete_secs));
    text.push_str(&format!("• 允许公开收录：{}\n", on(gs.allow_public_index)));
    text.push_str(&format!("• 安全模式：{}\n", on(gs.safe_mode)));
    text.push_str(&format!("• 入群验证：{}\n", on(gs.captcha_enabled)));
    text.push_str(&format!(
        "• 欢迎消息：{}\n",
        if gs.welcome_config.is_some() { "✅ 已配置" } else { "❌ 未配置" }
    ));
    text.push_str(&format!("• 违禁词：<code>{} 项</code>", gs.shield_words.len()));
    let _ = ctx.bot_username();

    let btn = |label: String, action: &str| {
        ButtonSpec::callback(label, format!("a:group.settings.toggle:chat_id={}:setting={action}", gs.chat_id))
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
    ];
    view(text, rows)
}
