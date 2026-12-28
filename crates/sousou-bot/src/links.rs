//! 交付链接构造辅助：search intent 深链在适配边界统一签发。
//! 保留现有行为：预览返回不可解析占位，真实运行走 TrafficLinkBuilder。

use sousou_core::*;

use crate::context::CapabilityContext;
use crate::view_support::query_token;

pub(crate) async fn search_intent_link(
    ctx: &dyn CapabilityContext,
    keyword: &str,
    placement: &str,
) -> Option<String> {
    let keyword = keyword.trim();
    if keyword.is_empty() {
        return None;
    }
    if ctx.preview() {
        return Some(format!(
            "https://t.me/{}?start=preview_search_{}",
            ctx.bot_username(),
            query_token(keyword)
        ));
    }
    let actor = ActorContext {
        tg_user_id: None,
        identity_source: IdentitySource::BotApi,
        bot_id: ctx.bot_id(),
        bot_username: ctx.bot_username().to_string(),
        chat_id: None,
        chat_type: ChatKind::Private,
        entry_kind: EntryKind::DeepLink,
        display_name: String::new(),
    };
    let builder = crate::render_frame::live_link_builder(ctx);
    builder
        .search_deep_link(&actor, &TrafficRef::default(), keyword, EntryKind::DeepLink, placement)
        .await
        .ok()
        .flatten()
}
pub(crate) async fn referral_link(ctx: &dyn CapabilityContext, uid: i64) -> String {
    let builder = crate::render_frame::live_link_builder(ctx);
    match builder.referral_deep_link(uid, EntryKind::DeepLink).await {
        Ok(Some(link)) => link,
        _ => format!("https://t.me/{}?start=preview_invite_{}", ctx.bot_username(), uid),
    }
}